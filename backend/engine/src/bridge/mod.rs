//! A helper owns its processes even while disconnected. Only the queue owns a database.
//!
//!     helper clients -> local proxy <- management SSH -> queue orders
//!                       server       <- one SSH per attempt -> worker controller

mod helper;
mod hub;
pub mod lifecycle;
#[cfg(test)]
mod tests;
mod transport;

pub use comsolq_shared::settings::Pin;
pub use helper::{helper, installed};
pub use hub::{Hub, Update};

use crate::settings::probe::{self, Description};
use crate::shared::Result;
use comsolq_engine::relay::Peer;
use comsolq_shared::python::PythonEnvironment;
use comsolq_shared::settings::{Usage, Utilization};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(10);
// Fresh for each registration lifetime, stable across management reconnects.
type Owner = [u8; 32];

const COMMAND: Duration = Duration::from_secs(3600);

fn isolated_only() -> bool {
    #[cfg(feature = "test-lab")]
    if comsolq_engine::lab::enabled() {
        return false;
    }
    std::env::var_os("COMSOLQ_HOME").is_some()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Helper {
    pub pin: Pin,
    pub info: Description,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Sample {
    #[serde(default)]
    busy: bool,
    usage: Usage,
    disk: f64,
    total: f64,
    pub commit_free_mb: Option<u64>,
    pub commit_total_mb: Option<u64>,
    pub gpu_used_mb: Option<u64>,
    pub gpu_free_mb: Option<u64>,
    gpu_load: Option<GpuLoad>,
}

#[derive(Serialize, Deserialize)]
struct Report {
    #[serde(flatten)]
    sample: Sample,
    /// Omission means no change on this connection. An empty list withdraws all environments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    python_environments: Option<Vec<PythonEnvironment>>,
}

/// Send the age of the last GPU refresh so the computers need no shared clock.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct GpuLoad {
    age_ms: u32,
    percent: f64,
}

impl Sample {
    pub fn gpu_load_at(self, received_at: i64) -> Option<Utilization> {
        let load = self.gpu_load?;
        Some(Utilization { at_ms: received_at.saturating_sub(i64::from(load.age_ms)), percent: load.percent })
    }
}

impl Report {
    fn read(body: Value) -> Result<Self> {
        let report: Self = serde_json::from_value(body)?;
        let sample = report.sample;
        let sizes = [sample.commit_free_mb, sample.commit_total_mb, sample.gpu_used_mb, sample.gpu_free_mb];
        if sizes.into_iter().flatten().any(|mb| mb > u64::from(u32::MAX))
            || sample.commit_free_mb.zip(sample.commit_total_mb).is_some_and(|(free, total)| free > total)
            || sample.gpu_load.is_some_and(|load| !(0.0..=100.).contains(&load.percent))
            || !(0.0..=sample.total).contains(&sample.disk)
            || sample.usage.cores < 0.0
            || sample.usage.memory < 0.0
        {
            return Err("Invalid helper usage readings.".into());
        }
        Ok(report)
    }
}

impl Helper {
    fn read(peer: &Peer) -> Result<Self> {
        let helper: Self = serde_json::from_value(peer.call("helper.info", Value::Null, TIMEOUT)?)?;
        probe::validate(&helper.info)?;
        let pin = &helper.pin;
        if pin.id.len() != 32
            || !pin.id.bytes().all(|c| c.is_ascii_hexdigit())
            || pin.folder != helper.info.folder
            || peer.replay() != pin.replay
        {
            return Err("The helper returned an invalid identity or job folder.".into());
        }
        Ok(helper)
    }
}

/// A check can read the identity but cannot start work, attach clients or replace an existing link.
pub fn inspect(address: &str) -> Result<Helper> {
    let peer = transport::connect(address, |_, _, _| Err("This is a read-only check.".into()))?;
    let result = Helper::read(&peer);
    peer.close();
    result
}

pub fn registered(db: &Connection, id: &str) -> Result<Option<Pin>> {
    let value: Option<String> =
        db.query_row("SELECT value FROM setting WHERE name='helper:'||?", [id], |r| r.get(0)).optional()?;
    Ok(value.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// Removing a computer keeps its pin for undo and any outstanding receipts.
pub fn register(db: &Connection, id: &str, pin: &Pin, adding: bool) -> Result<()> {
    if let Some(old) = registered(db, id)? {
        if old != *pin {
            return Err("This address no longer points to the registered helper and job folder.".into());
        }
    } else if adding {
        let value = serde_json::to_string(pin)?;
        let other: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM setting WHERE name LIKE 'helper:%' AND json_extract(value,'$.id')=?)",
            [&pin.id],
            |row| row.get(0),
        )?;
        if other {
            return Err("This helper is already registered under another name.".into());
        }
        db.execute("INSERT INTO setting(name,value) VALUES ('helper:'||?, ?)", params![id, value])?;
    }
    Ok(())
}
