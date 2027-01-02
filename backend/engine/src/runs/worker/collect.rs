//! Move only new exports. Never let an input, a log or an older result satisfy a wildcard.
use super::{Artifact, Control, End, Receiver, Requests, Spec, check_folder, open_regular, paths};
use crate::runs::{
    command::{BATCH_LOG, SAVED_MODEL, SCRIPT_LOG},
    outputs,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use paths::{RUNNER, USAGE};

fn export(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else { return false };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "csv"
            | "tsv"
            | "txt"
            | "dat"
            | "xlsx"
            | "mat"
            | "vtk"
            | "vtu"
            | "png"
            | "bmp"
            | "jpg"
            | "jpeg"
            | "tif"
            | "tiff"
            | "svg"
            | "eps"
            | "gif"
            | "avi"
            | "mp4"
            | "mov"
            | "webm"
    )
}

fn record(spec: &Spec, category: &str, name: &str, problem: Option<String>) -> io::Result<Artifact> {
    let path = spec.category(category).join(name);
    check_folder(path.parent().ok_or_else(|| io::Error::other("Missing file folder."))?)?;
    let mut file = open_regular(&path)?;
    let mut hash = Sha256::new();
    let bytes = io::copy(&mut file, &mut hash)?;
    Ok(Artifact {
        category: category.into(),
        path: spec.relative(name),
        bytes,
        sha256: Some(format!("{:x}", hash.finalize())),
        problem,
    })
}

pub(super) fn publish(from: &Path, to: &Path) -> io::Result<()> {
    open_regular(from)?;
    let mut staged = tempfile::TempPath::try_from_path(from)?;
    staged.disable_cleanup(true);
    staged.persist_noclobber(to).map_err(|e| io::Error::other(format!("Cannot place {}. {}", to.display(), e.error)))
}

fn transfer(
    spec: &Spec,
    end: &mut End,
    from: &str,
    category: &str,
    name: &str,
    problem: Option<String>,
) -> io::Result<()> {
    paths::leaf(name)?;
    let folder = spec.category(category);
    check_folder(&folder)?;
    check_folder(&spec.work)?;
    if let Some(old) = previous(spec, category, name, true, spec.resume.is_some())? {
        end.files.push(old);
    }
    publish(&spec.work.join(from), &folder.join(name))?;
    end.files.push(record(spec, category, name, problem)?);
    Ok(())
}

/// Keep the old log with its attempt number, even if the new attempt ran elsewhere.
pub(super) fn previous(
    spec: &Spec,
    category: &str,
    name: &str,
    incoming: bool,
    recovering: bool,
) -> io::Result<Option<Artifact>> {
    let folder = spec.category(category);
    let dest = folder.join(name);
    if spec.number > 1 && (category == "logs" || category == "model" && name == "partial.mph") {
        check_folder(&folder)?;
        let (stem, ext) = name.rsplit_once('.').ok_or_else(|| io::Error::other("Missing file extension."))?;
        let old = format!("{stem}-{}.{ext}", spec.number - 1);
        if incoming && paths::exists(&dest)? {
            publish(&dest, &folder.join(&old))?;
        } else if !recovering || !paths::exists(&folder.join(&old))? {
            return Ok(None);
        }
        return record(spec, category, &old, None).map(Some);
    }
    Ok(None)
}

// Check the entire set before publishing any names shared by successive attempts.
fn results(spec: &Spec, inputs: &BTreeSet<String>, end: &mut End) -> io::Result<BTreeMap<String, Option<String>>> {
    let mut exports = BTreeMap::new();
    let check = !end.stopped && end.error.is_none();
    let mut requests = spec
        .patterns
        .iter()
        .map(|name| Ok((name, outputs::pattern(name).map_err(io::Error::other)?, false)))
        .collect::<io::Result<Vec<_>>>()?;
    for (name, dir) in paths::entries(&spec.work)? {
        if dir || inputs.contains(&name) || paths::reserved(&name) {
            continue;
        }
        let mut declared = false;
        for (_, pattern, found) in &mut requests {
            if pattern.matches(&name) {
                declared = true;
                *found = true;
            }
        }
        let path = spec.work.join(&name);
        let size = open_regular(&path)?.metadata()?.len();
        if !declared && (spec.python.is_some() || !export(&name)) || size == 0 && !(declared && check) {
            continue;
        }
        let problem = if declared && check { outputs::check(&path, &name, spec.python.is_none()).err() } else { None };
        exports.insert(name, problem);
    }
    if check {
        let mut missing = BTreeSet::new();
        for (name, _, found) in requests {
            if !found && missing.insert(name) {
                end.files.push(Artifact {
                    category: "results".into(),
                    path: spec.relative(name),
                    bytes: 0,
                    sha256: None,
                    problem: Some(format!("{name} was not written.")),
                });
            }
        }
        end.error =
            exports.values().flatten().next().cloned().or_else(|| end.files.iter().find_map(|f| f.problem.clone()));
    }
    Ok(exports)
}

pub(super) fn model_name(spec: &Spec) -> io::Result<String> {
    let stem = spec.script.rsplit_once('.').ok_or_else(|| io::Error::other("Missing script extension."))?.0;
    Ok(format!("{stem}-result_store.mph"))
}

fn model(spec: &Spec, end: &mut End, requests: &Requests) -> io::Result<()> {
    let partial = end.stopped || end.error.is_some();
    let mut saved = None;
    for name in [SAVED_MODEL, "out.mph"] {
        if paths::exists(&spec.work.join(name))? {
            saved = Some(name);
            break;
        }
    }
    let Some(saved) = saved else {
        if !partial && requests.keep {
            end.error = Some("COMSOL did not save the requested model.".into());
        }
        return Ok(());
    };
    if !partial && !requests.keep || requests.kill {
        return fs::remove_file(spec.work.join(saved));
    }
    let name = if partial { "partial.mph".into() } else { model_name(spec)? };
    let problem = (open_regular(&spec.work.join(saved))?.metadata()?.len() == 0).then(|| format!("{name} is empty."));
    if end.error.is_none() && !end.stopped {
        end.error.clone_from(&problem);
    }
    let name = if problem.is_some() { "partial.mph" } else { &name };
    transfer(spec, end, saved, "model", name, problem)
}

fn visit_attempt(spec: &Spec, mut visit: impl FnMut(String) -> io::Result<()>) -> io::Result<()> {
    let mut folders = vec![format!("attempt-{}", spec.number)];
    while let Some(folder) = folders.pop() {
        let dir = spec.category("other").join(&folder);
        for (name, is_dir) in paths::entries(&dir)? {
            let relative = format!("{folder}/{name}");
            if is_dir {
                folders.push(relative);
            } else {
                visit(relative)?;
            }
        }
    }
    Ok(())
}

/// Validate the whole attempt before moving results. A helper cannot replace
/// a terminal journal entry if a wildcard or an extra file makes it undeliverable.
fn portable_attempt(spec: &Spec) -> io::Result<()> {
    let mut files = Vec::new();
    visit_attempt(spec, |relative| {
        files.push(format!("other/{}", spec.relative(&relative)));
        Ok(())
    })?;
    crate::runs::transfer::names(files.iter().map(String::as_str)).map_err(io::Error::other)
}

pub(super) fn finish(
    spec: &Spec,
    inputs: &BTreeSet<String>,
    end: &mut End,
    requests: &mut Requests,
    controls: &Receiver<Control>,
) -> io::Result<()> {
    spec.discard_inputs(inputs)?;
    super::recovery::snapshot(spec, end)?;
    requests.receive(controls)?;
    end.stopped |= requests.stopped();
    let portable = if spec.python.is_some()
        && let Err(error) = portable_attempt(spec)
    {
        end.error = Some(format!("Cannot transfer the Python files. {error}"));
        false
    } else {
        true
    };
    // Leave incomplete exports in their attempt folder. A retry needs the same result names.
    let collect_results = if spec.python.is_some() {
        !end.stopped && end.error.is_none()
    } else {
        !requests.kill && end.error.as_deref().and_then(super::logs::memory_failure).is_none()
    };
    let mut exports = if collect_results { results(spec, inputs, end)? } else { BTreeMap::new() };
    requests.receive(controls)?;
    end.stopped |= requests.stopped();
    if spec.python.is_none() {
        model(spec, end, requests)?;
    }
    if end.error.is_none() && !end.stopped {
        for name in exports.keys() {
            transfer(spec, end, name, "results", name, None)?;
        }
    }
    let runner_path = spec.work.join(RUNNER);
    let mut runner = paths::open_checked(&runner_path, true)?;
    let result = if end.stopped { "Stopped." } else { end.error.as_deref().unwrap_or("All listed results passed.") };
    writeln!(runner, "{result}")?;
    drop(runner);
    for name in [BATCH_LOG, SCRIPT_LOG, RUNNER, USAGE] {
        if paths::exists(&spec.work.join(name))? {
            transfer(spec, end, name, "logs", name, None)?;
        }
    }
    if portable {
        visit_attempt(spec, |relative| {
            let problem = relative.split_once('/').and_then(|(_, name)| exports.remove(name)).flatten();
            end.files.push(record(spec, "other", &relative, problem)?);
            Ok(())
        })?;
    }
    Ok(())
}
