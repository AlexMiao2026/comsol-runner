//! A crash can separate a file move from the SQLite commit. Record identities before collection.
//! Restore only matching files and repeat the log and output checks.
use super::paths::{EXPORTS, RUNNER, USAGE};
use super::{End, Spec, check_folder, collect, identity, open_regular, paths};
use crate::runs::command::{BATCH_LOG, SAVED_MODEL, SCRIPT_LOG};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Write};

#[derive(Serialize, Deserialize)]
struct Snapshot {
    group: String,
    exit: Option<u32>,
    files: BTreeMap<String, (u64, u64, u64)>,
}

pub(super) fn snapshot(spec: &Spec, end: &End) -> io::Result<()> {
    let journal = spec.work.join(EXPORTS);
    if paths::exists(&journal)? {
        return if spec.resume.is_some() { Ok(()) } else { Err(io::Error::other("The export record already exists.")) };
    }
    let mut files = BTreeMap::new();
    for (name, dir) in paths::entries(&spec.work)? {
        if !dir && name != paths::JOURNAL {
            let id = identity(&open_regular(&spec.work.join(&name))?)?;
            files.insert(name, id);
        }
    }
    let mut runner = tempfile::NamedTempFile::new_in(&spec.work)?;
    if let Some(label) = &spec.display_id {
        writeln!(runner, "[{label}] [{}] [Attempt {}] Started with {} cores.", spec.id, spec.number, spec.cores)?;
    } else {
        writeln!(runner, "{} attempt {} with {} cores.", spec.id, spec.number, spec.cores)?;
    }
    if let Some(code) = end.exit {
        let program = if spec.python.is_some() { "Python" } else { "COMSOL" };
        writeln!(runner, "{program} exit code: {code}.")?;
    }
    files.insert(RUNNER.into(), identity(runner.as_file())?);
    runner.persist_noclobber(spec.work.join(RUNNER))?;
    let record = Snapshot { group: spec.group.clone(), exit: end.exit, files };
    let mut tmp = tempfile::NamedTempFile::new_in(&spec.work)?;
    serde_json::to_writer(&mut tmp, &record)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(journal)?;
    Ok(())
}

pub(super) fn restore(spec: &Spec) -> io::Result<Option<u32>> {
    let path = spec.work.join(EXPORTS);
    if !paths::exists(&path)? {
        return Ok(None);
    }
    let snapshot: Snapshot = serde_json::from_reader(io::BufReader::new(open_regular(&path)?))?;
    if snapshot.group != spec.group {
        return Err(io::Error::other("The saved exports belong to another attempt."));
    }
    for (name, id) in snapshot.files {
        paths::leaf(&name)?;
        let original = spec.work.join(&name);
        if paths::exists(&original)? {
            if identity(&open_regular(&original)?)? != id {
                return Err(io::Error::other(format!("{name} changed during collection.")));
            }
            continue;
        }
        let (category, targets) = match name.as_str() {
            SCRIPT_LOG | BATCH_LOG | RUNNER | USAGE => ("logs", vec![name.clone()]),
            SAVED_MODEL | "out.mph" => ("model", vec![collect::model_name(spec)?, "partial.mph".into()]),
            _ => ("results", vec![name.clone()]),
        };
        let folder = spec.category(category);
        check_folder(&folder)?;
        let mut restored = false;
        for target in targets {
            let file = folder.join(target);
            if paths::exists(&file)? && identity(&open_regular(&file)?)? == id {
                collect::publish(&file, &original)?;
                restored = true;
                break;
            }
        }
        // An unrequested solved model may already have been discarded.
        if !restored && category != "model" {
            return Err(io::Error::other(format!("Cannot find the original {name} from this attempt.")));
        }
    }
    Ok(snapshot.exit)
}
