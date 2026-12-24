//! Only the helper knows the requested destination. Its receipt follows publication,
//! so losing a connection leaves the results protected on the queue.

use super::{
    fetch::{self, Destination},
    paths,
    work::{Entry, Run},
};
use crate::{gateway::Origin, shared::Result};
use comsolq_engine::runs::transfer::{self, Manifest, Transfers};
use comsolq_shared::connection;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    path::PathBuf,
};
use tempfile::TempDir;

pub(super) struct Shipment {
    origin: Origin,
    folder: TempDir,
    manifest: Manifest,
}

impl Shipment {
    pub fn new(origin: Origin) -> Result<Self> {
        Ok(Self { origin, folder: tempfile::tempdir_in(connection::home())?, manifest: Vec::new() })
    }

    pub fn add(&mut self, input: File, entry: &Entry, runs: &[Run], dry: bool) -> Result<String> {
        let path = Destination::name(entry, runs);
        let hash = if dry {
            paths::digest(input, std::io::sink())?
        } else {
            let target = self.folder.path().join(path.split('/').collect::<PathBuf>());
            fs::create_dir_all(paths::parent(&target)?)?;
            paths::digest(input, File::create_new(target)?)?
        };
        self.manifest.push(transfer::Entry { path, bytes: entry.bytes, sha256: hash.clone() });
        Ok(hash)
    }

    pub fn send(self, runs: &[Run], dry: bool) -> Result<String> {
        transfer::validate(&self.manifest)?;
        let mut data = serde_json::to_value(runs)?;
        for row in data.as_array_mut().ok_or("Missing run list.")? {
            row.as_object_mut().ok_or("Missing run.")?.remove("root");
        }
        self.origin.fetch(self.folder.path(), self.manifest, data, dry)
    }
}

pub struct Receiving {
    dest: Destination,
    dry: bool,
    folder: TempDir,
    offer: Option<(Manifest, Vec<Run>)>,
    incoming: Option<(Transfers, String)>,
    published: bool,
}

impl Drop for Receiving {
    fn drop(&mut self) {
        if let Some((registry, token)) = self.incoming.take() {
            registry.revoke(&token);
        }
    }
}

impl Receiving {
    pub fn new(to: String, replace: bool, dry: bool) -> Result<Self> {
        let dest = Destination::helper(to, replace)?;
        let folder = tempfile::tempdir_in(connection::home())?;
        Ok(Self { dest, dry, folder, offer: None, incoming: None, published: false })
    }

    pub fn deliver(&mut self, transfers: &Transfers, method: &str, body: &Value) -> std::result::Result<Value, String> {
        self.accept(transfers, method, body).map_err(|e| e.to_string())
    }

    fn accept(&mut self, transfers: &Transfers, method: &str, body: &Value) -> Result<Value> {
        let root = self.folder.path().join("downloads");
        match method {
            "gateway.offer" if self.offer.is_none() && !self.published => {
                let files: Manifest = serde_json::from_value(body["manifest"].clone())?;
                transfer::validate(&files)?;
                let runs: Vec<Run> = serde_json::from_value(body["runs"].clone())?;
                let token = if self.dry {
                    Value::Null
                } else {
                    let token = transfers.incoming(&root, files.clone())?;
                    self.incoming = Some((transfers.clone(), token.clone()));
                    json!(token)
                };
                self.offer = Some((files, runs));
                Ok(token)
            }
            "gateway.publish" if !self.published => {
                let (files, runs) = self.offer.take().ok_or("Missing fetch offer.")?;
                self.published = true;
                if let Some((registry, token)) = self.incoming.take() {
                    registry.revoke(&token);
                }
                let mut seen = HashSet::new();
                let mut copies = Vec::new();
                for file in files {
                    let mut copy = self.dest.copy(&file.path, self.dry, &mut seen)?;
                    if let Some(output) = copy.output.as_mut() {
                        let path = root.join(file.path.split('/').collect::<PathBuf>());
                        let (input, stamp) = paths::open(&path)?.ok_or("The download did not finish.")?;
                        if stamp.bytes != file.bytes || paths::digest(input, output)? != file.sha256 {
                            return Err(format!("{} changed during download.", file.path).into());
                        }
                    }
                    copy.compare(&file.sha256)?;
                    copies.push(copy);
                }
                if let Some(table) = self.dest.table(&runs, self.dry, &mut seen)? {
                    copies.push(table);
                }
                if !self.dry {
                    let mut changes = paths::Restored::default();
                    fetch::install(&copies, &mut changes)?;
                    changes.commit();
                }
                Ok(json!(self.dest.folder))
            }
            _ => Err("Unexpected fetch request.".into()),
        }
    }
}
