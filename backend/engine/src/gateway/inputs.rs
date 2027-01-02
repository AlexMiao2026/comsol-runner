//! Resolve script paths only on the submitting host. Stage from the verified flat snapshot.

use super::Origin;
use crate::{shared::Result, submission};
use comsolq_engine::{
    relay::Peer,
    runs::{
        transfer::{self, Manifest, Transfers},
        worker,
    },
};
use comsolq_shared::{
    connection,
    work::{self, Action, Measure},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
};
use tempfile::TempDir;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Upload {
    token: String,
    manifest: Manifest,
    sources: BTreeMap<String, String>,
}

pub(super) struct Sent {
    pub upload: Upload,
    transfers: Transfers,
    _folder: TempDir,
}

impl Drop for Sent {
    fn drop(&mut self) {
        self.transfers.revoke(&self.upload.token)
    }
}

pub struct Snapshot {
    folder: TempDir,
    pub sources: BTreeMap<String, String>,
}

impl Snapshot {
    pub fn root(&self) -> PathBuf {
        self.folder.path().join("received")
    }
}

fn text(path: &Path) -> Result<String> {
    Ok(path.to_str().ok_or("Expected a Unicode path.")?.to_owned())
}

fn regular(path: &Path) -> Result<File> {
    worker::check_folder(path.parent().ok_or("Missing source folder.")?)?;
    Ok(worker::open_regular(path)?)
}

// Check each directory before walking back through it. Canonicalizing first could follow a junction.
fn local(path: &Path) -> Result<PathBuf> {
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                worker::check_folder(&current)?;
                if !current.pop() {
                    return Err("The input is outside the volume.".into());
                }
            }
            _ => current.push(component),
        }
    }
    Ok(current)
}

fn add(folder: &Path, sources: &mut BTreeMap<String, String>, input: &Path) -> Result<String> {
    let path = local(input)?;
    let name = submission::leaf(&path)?.to_owned();
    let source = text(&path)?;
    if let Some(old) = sources.get(&name) {
        if *old != source {
            return Err(format!("Two inputs have the name {name}.").into());
        }
    } else {
        transfer::copy_stable(&path, &folder.join(&name))?;
        sources.insert(name.clone(), source);
    }
    Ok(name)
}

fn receipt(project: &str, path: &str, hash: &str) -> Result<PathBuf> {
    let key = Sha256::digest(serde_json::to_vec(&(project, path, hash))?);
    Ok(connection::home().join("input-receipts").join(format!("{key:x}")))
}

pub(super) fn capture(action: &mut Action) -> Result<Snapshot> {
    let (files, runs, python) = match action {
        Action::Submit(s) => {
            let python = s.python_options()?;
            (&mut s.files[..], s.runs.as_mut(), python)
        }
        Action::Measure(Measure::File { file, .. }) => {
            if comsolq_shared::python::is_script(&*file) {
                return Err("Python jobs have no mesh to measure.".into());
            }
            (std::slice::from_mut(file), None, None)
        }
        _ => return Err("Expected script or model files.".into()),
    };
    let folder = tempfile::tempdir_in(connection::home())?;
    let root = folder.path().join("received");
    let inputs = root.join("input");
    fs::create_dir_all(&inputs)?;
    let mut sources = BTreeMap::new();
    for file in files {
        let path = local(Path::new(file))?;
        *file = add(&inputs, &mut sources, &path)?;
        if let Some(options) = &python {
            let settings = submission::inspect_python(&fs::read_to_string(inputs.join(&*file))?, file, options)?;
            for input in settings.inputs {
                add(&inputs, &mut sources, &submission::path_relative_to(&path, &input)?)?;
            }
        } else if let Some(class) = file.strip_suffix(".java") {
            for input in submission::inspect_script(&fs::read_to_string(inputs.join(&*file))?, class)?.inputs {
                add(&inputs, &mut sources, &submission::path_relative_to(&path, &input)?)?;
            }
        }
    }
    if let Some(csv) = runs {
        let saved = root.join("runs.csv");
        transfer::copy_stable(&local(Path::new(csv))?, &saved)?;
        *csv = text(&saved)?;
    }
    Ok(Snapshot { folder, sources })
}

pub(super) fn send(transfers: &Transfers, req: &mut work::Request, snapshot: Snapshot) -> Result<Sent> {
    let root = snapshot.root();
    let Snapshot { folder, sources } = snapshot;
    let mut names: Vec<_> = sources.keys().map(|name| format!("input/{name}")).collect();
    if let Action::Submit(submit) = &mut req.action
        && let Some(csv) = &mut submit.runs
    {
        *csv = "runs.csv".into();
        names.push(csv.clone());
    }
    let manifest = transfer::manifest(&root, names)?;
    if matches!(req.action, Action::Submit(_)) && !req.context.dry_run {
        // After cleaning, reruns require a local receipt matching the project, path and submitted bytes.
        worker::ensure_folder(&connection::home().join("input-receipts"))?;
        for entry in &manifest {
            if let Some(name) = entry.path.strip_prefix("input/") {
                let record = receipt(&req.context.project, &sources[name], &entry.sha256)?;
                match File::create_new(&record) {
                    Ok(file) => file.sync_all()?,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        regular(&record)?;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    let token = transfers.outgoing(&root, manifest.clone())?;
    Ok(Sent { upload: Upload { token, manifest, sources }, transfers: transfers.clone(), _folder: folder })
}

pub(super) fn receive(peer: &Peer, action: &mut Action, upload: Upload) -> Result<Snapshot> {
    let (files, runs) = match action {
        Action::Submit(s) => (&mut s.files[..], s.runs.as_mut()),
        Action::Measure(Measure::File { file, .. }) => (std::slice::from_mut(file), None),
        _ => return Err("Expected script or model files.".into()),
    };
    let Upload { token, manifest, sources } = upload;
    transfer::validate(&manifest)?;
    if manifest.len() != sources.len() + usize::from(runs.is_some()) {
        return Err("Unexpected number of inputs.".into());
    }
    for entry in &manifest {
        if entry.path == "runs.csv" && runs.is_some() {
            continue;
        }
        let name = entry.path.strip_prefix("input/").ok_or("Invalid input folder.")?;
        if name.contains('/') || !sources.contains_key(name) {
            return Err("Unknown input.".into());
        }
    }
    let folder = tempfile::tempdir_in(connection::home())?;
    let root = folder.path().join("received");
    for file in files {
        if !sources.contains_key(file) {
            return Err("Unknown script or model.".into());
        }
        submission::input_name(file)?;
        *file = text(&root.join("input").join(&*file))?;
    }
    if let Some(csv) = runs {
        *csv = text(&root.join("runs.csv"))?;
    }
    transfer::pull(peer, &token, &root, &manifest)?;
    Ok(Snapshot { folder, sources })
}

pub(super) fn restore(transfers: &Transfers, project: &str, body: &Value) -> Result<Sent> {
    let (source, hash): (String, String) = serde_json::from_value(body.clone())?;
    regular(&receipt(project, &source, &hash)?).map_err(|_| "No matching input receipt in this project.")?;
    let path = Path::new(&source);
    let name = submission::leaf(path)?;
    // Never expose the live source between checking its checksum and starting the transfer.
    let folder = tempfile::tempdir_in(connection::home())?;
    transfer::copy_stable(path, &folder.path().join(name))?;
    let manifest = transfer::manifest(folder.path(), vec![name.to_owned()])?;
    if manifest[0].sha256 != hash {
        return Err("The input changed since the earlier submission.".into());
    }
    let token = transfers.outgoing(folder.path(), manifest.clone())?;
    Ok(Sent {
        upload: Upload { token, manifest, sources: BTreeMap::new() },
        transfers: transfers.clone(),
        _folder: folder,
    })
}

impl Origin {
    pub fn restore(&self, source: &Path, name: &str, hash: &str) -> Result<TempDir> {
        let upload: Upload = serde_json::from_value(self.call("gateway.restore", json!((source, hash)))?)?;
        if upload.manifest.len() != 1 || upload.manifest[0].path != name || upload.manifest[0].sha256 != hash {
            return Err("The helper returned another input.".into());
        }
        let temp = tempfile::tempdir_in(connection::home())?;
        transfer::pull(&self.peer, &upload.token, &temp.path().join("input"), &upload.manifest)?;
        Ok(temp)
    }
}
