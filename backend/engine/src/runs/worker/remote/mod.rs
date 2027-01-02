//! A helper owns the child. A connection only carries uploads, controls and journal reads.
//! The queue acknowledges the last record separately, after committing the files and result.

mod activity;
mod client;
mod files;
mod journal;
mod link;
mod server;
use super::tails;
pub use activity::Activity;
#[cfg(test)]
mod tests;

pub use client::{ack, run};
pub use link::Link;
pub use server::Server;

/// Maximum number of events awaiting a durable sequence confirmation per reader.
pub const EVENT_BATCH: usize = 16;

use super::{Control, End, Event, RunError, Spec, command, paths};
use crate::runs::transfer::Manifest;
use comsolq_shared::queue::Param;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

#[derive(Debug, Deserialize, Serialize)]
pub struct Record {
    pub sequence: u64,
    pub at_ms: i64,
    pub update: Update,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Update {
    Event(Event),
    End(End),
    /// The queue could not save the helper's files. This never advances the journal.
    #[serde(skip)]
    DeliveryBlocked(String),
    /// A local observation. Only a numbered worker event can confirm a remote end.
    #[serde(skip)]
    Unconfirmed {
        reason: String,
        detached: bool,
    },
}

impl Update {
    pub fn outcome(result: Result<End, RunError>) -> Self {
        match result {
            Ok(end) => Self::End(end),
            Err(RunError::BeforeLaunch(error)) => Self::End(End { error: Some(error), ..End::default() }),
            Err(RunError::Unconfirmed(reason)) => Self::Unconfirmed { reason, detached: true },
        }
    }
}

// Only the random part of the queue's process group is portable.
fn token(group: &str) -> io::Result<&str> {
    let key = group.strip_prefix(r"Local\").unwrap_or(group).strip_prefix("comsolq-").unwrap_or("");
    check_key(key)?;
    Ok(key)
}

pub fn check_key(key: &str) -> io::Result<()> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b)) {
        return Err(io::Error::other("Invalid attempt key."));
    }
    Ok(())
}

/// No process IDs, executable names, or host paths cross this boundary.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Order {
    key: String,
    replay: bool,
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_id: Option<String>,
    number: u32,
    class: String,
    script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    python: Option<comsolq_shared::python::PythonJob>,
    kind: String,
    study: Option<String>,
    params: Vec<Param>,
    patterns: Vec<String>,
    cores: u32,
    gpu: bool,
    gpu_able: bool,
    java_io: bool,
    inputs: Manifest,
}

impl Order {
    fn from_spec(spec: &Spec) -> io::Result<Self> {
        let home = command::replay_home()?;
        if let Some(root) = &home
            && !spec.folder.canonicalize()?.starts_with(root)
        {
            return Err(io::Error::other("Replay must stay inside COMSOLQ_HOME."));
        }
        spec.validate()?;
        Ok(Self {
            key: token(&spec.group)?.into(),
            replay: home.is_some(),
            id: spec.id.clone(),
            display_id: spec.display_id.clone(),
            number: spec.number,
            class: spec.class.clone(),
            script: spec.script.clone(),
            python: spec.python.clone(),
            kind: spec.kind.clone(),
            study: spec.study.clone(),
            params: spec.params.clone(),
            patterns: spec.patterns.clone(),
            cores: spec.cores,
            gpu: spec.gpu,
            gpu_able: spec.gpu_able,
            java_io: spec.java_io,
            inputs: files::inputs(spec)?,
        })
    }

    fn local(&self, dir: &Path, comsol: &Path) -> io::Result<Spec> {
        check_key(&self.key)?;
        if self.display_id.as_ref().is_some_and(|id| id.is_empty() || id.contains(char::is_control)) {
            return Err(io::Error::other("Invalid experiment label."));
        }
        let folder = dir.join(paths::base_job(&self.id)?);
        paths::leaf(&self.class)?;
        paths::leaf(&self.script)?;
        if self.number == 0 || self.cores == 0 || self.patterns.is_empty() {
            return Err(io::Error::other("Check the attempt, core count and result names."));
        }
        for pattern in &self.patterns {
            crate::runs::outputs::pattern(pattern).map_err(io::Error::other)?;
        }
        let mut other = folder.join("other");
        if self.id.contains('.') {
            other.push(&self.id);
        }
        let group = format!("comsolq-{}", self.key);
        #[cfg(windows)]
        let group = format!(r"Local\{group}");
        let spec = Spec {
            id: self.id.clone(),
            display_id: self.display_id.clone(),
            work: other.join(format!("attempt-{}", self.number)),
            folder,
            group,
            number: self.number,
            comsol: comsol.into(),
            class: self.class.clone(),
            script: self.script.clone(),
            python: self.python.clone(),
            python_originals: if self.python.is_some() { self.inputs.clone() } else { vec![] },
            kind: self.kind.clone(),
            study: self.study.clone(),
            params: self.params.clone(),
            patterns: self.patterns.clone(),
            cores: self.cores,
            gpu: self.gpu,
            gpu_able: self.gpu_able,
            java_io: self.java_io,
            keep_model: false,
            resume: None,
        };
        files::validate_inputs(&spec, &self.inputs)?;
        Ok(spec)
    }
}

#[derive(Serialize, Deserialize)]
struct Prepared {
    upload: Option<String>,
    serial: u64,
}

#[derive(Serialize, Deserialize)]
struct Read {
    logs: [u64; 2],
    key: String,
    after: u64,
    serial: u64,
    controls: Vec<Control>,
}

#[derive(Serialize, Deserialize)]
struct Batch {
    logs: tails::Changes,
    records: Vec<Record>,
    download: Option<String>,
}
