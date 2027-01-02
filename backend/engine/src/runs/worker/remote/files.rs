//! A transfer is confined to one attempt. Old logs on the queue computer can
//! belong to an earlier attempt made on a different helper.
use super::{End, Spec, command, paths};
use crate::runs::transfer::{self, Entry, Manifest};
use crate::runs::worker::{check_folder, collect, ensure_folder, open_regular};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn local(root: &Path, name: &str) -> PathBuf {
    root.join(name.split('/').collect::<PathBuf>())
}

pub(super) fn inputs(spec: &Spec) -> io::Result<Manifest> {
    if let Some(files) = spec.python_inputs()? {
        let names = files.into_iter().map(|name| format!("original/{name}")).collect();
        return transfer::manifest(&spec.folder, names).map_err(io::Error::other);
    }
    let mut names = Vec::new();
    for (folder, prefix, compiled) in [
        (spec.folder.join("original"), "original/".into(), false),
        (spec.category("other"), format!("other/{}", spec.relative("")), true),
    ] {
        for (name, dir) in paths::entries(&folder)? {
            if !compiled || !dir && name.ends_with(".class") {
                names.push(format!("{prefix}{name}"));
            }
        }
    }
    names.sort();
    transfer::manifest(&spec.folder, names).map_err(io::Error::other)
}

pub(super) fn validate_inputs(spec: &Spec, list: &Manifest) -> io::Result<()> {
    transfer::validate(list).map_err(io::Error::other)?;
    if let Some(files) = spec.python_inputs()? {
        let originals = list.iter().map(|entry| entry.path.strip_prefix("original/"));
        if !originals.eq(files.iter().map(|name| Some(name.as_str()))) {
            return Err(io::Error::other("The Python inputs do not match the declared files."));
        }
        return Ok(());
    }
    let compiled = format!("other/{}", spec.relative(""));
    let mut class = false;
    let mut script = false;
    for item in list {
        let name = if let Some(name) = item.path.strip_prefix("original/") {
            script |= name == spec.script;
            name
        } else if let Some(name) = item.path.strip_prefix(&compiled).filter(|n| n.ends_with(".class")) {
            class |= name == spec.class;
            name
        } else {
            return Err(io::Error::other("Only the original inputs and compiled classes can be sent."));
        };
        paths::leaf(name)?;
        if paths::reserved(name) {
            return Err(io::Error::other("An input uses a name reserved by the runner."));
        }
    }
    if !script || !class {
        return Err(io::Error::other("The original script or its class is missing."));
    }
    Ok(())
}

pub(super) fn outputs(spec: &Spec, end: &End) -> io::Result<Manifest> {
    let mut list = Manifest::new();
    let prefix = spec.relative("");
    let attempt = format!("attempt-{}/", spec.number);
    for f in &end.files {
        let invalid = || io::Error::other("A result is outside this attempt.");
        let name = f.path.strip_prefix(&prefix).ok_or_else(invalid)?;
        match f.category.as_str() {
            "other" if name.starts_with(&attempt) => {}
            "logs" if [command::BATCH_LOG, command::SCRIPT_LOG, paths::RUNNER, paths::USAGE].contains(&name) => {}
            "model" if spec.python.is_none() && (name == "partial.mph" || name == collect::model_name(spec)?) => {}
            "results" => {
                paths::leaf(name)?;
                if f.sha256.is_none() && f.problem.is_some() && f.bytes == 0 {
                    continue;
                }
            }
            _ => return Err(invalid()),
        }
        list.push(Entry {
            path: format!("{}/{}", f.category, f.path),
            bytes: f.bytes,
            sha256: f.sha256.clone().ok_or_else(invalid)?,
        });
    }
    transfer::validate(&list).map_err(io::Error::other)?;
    Ok(list)
}

fn previous(spec: &Spec, stage: &Path, end: &mut End) -> io::Result<()> {
    if spec.number < 2 {
        return Ok(());
    }
    let mut old = Vec::new();
    for file in &end.files {
        if file.category != "logs" && file.category != "model" {
            continue;
        }
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let source = local(stage, &format!("{}/{}", file.category, file.path));
        check_folder(source.parent().unwrap())?;
        if let Some(backup) = collect::previous(spec, &file.category, name, paths::exists(&source)?, true)? {
            old.push(backup);
        }
    }
    end.files.extend(old);
    Ok(())
}

/// A restart may find some files already moved from the private download folder.
/// Recheck the whole final set before releasing the terminal event to the queue.
pub(super) fn install(spec: &Spec, stage: &Path, list: &Manifest, end: &mut End) -> io::Result<()> {
    check_folder(stage)?;
    previous(spec, stage, end)?;
    for entry in list {
        let source = local(stage, &entry.path);
        let dest = local(&spec.folder, &entry.path);
        check_folder(source.parent().unwrap())?;
        ensure_folder(dest.parent().unwrap())?;
        if paths::exists(&source)? {
            collect::publish(&source, &dest)?;
        }
    }
    transfer::verify(&spec.folder, list).map_err(io::Error::other)
}

/// Only remove entries still matching the acknowledged bytes. Missing entries
/// are allowed when retrying an acknowledgement interrupted by a crash.
pub(super) fn remove(root: &Path, list: &Manifest) -> io::Result<()> {
    for entry in list {
        let path = local(root, &entry.path);
        check_folder(path.parent().unwrap())?;
        if paths::exists(&path)? {
            let id = paths::identity(&open_regular(&path)?)?;
            transfer::verify(root, &vec![entry.clone()]).map_err(io::Error::other)?;
            if paths::identity(&open_regular(&path)?)? != id {
                return Err(io::Error::other("The file changed before cleanup."));
            }
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
