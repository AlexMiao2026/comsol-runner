//! The page Settings: every computer, and how much of it COMSOL may use.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Change { machine: String, change: Change },
}

/// What the owner sets for a computer. `None` stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_limit: Option<u32>,
    /// GB
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_allowed: Option<bool>,
    /// GB of disk that stay free. With less, no new job starts there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_keep: Option<u32>,
    /// It takes no new jobs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    /// `win`, `lab-pc`. It stays the same when the computer is renamed.
    pub id: String,
    pub name: String,
    /// What stands after `ssh`. `None`: this computer.
    pub address: Option<String>,
    /// `Windows 11`
    pub system: String,
    /// `Core i9`
    pub chip: String,

    pub cores: u32,
    /// The most that COMSOL may use, as the next one.
    pub core_limit: u32,
    pub memory: u32,
    pub memory_limit: u32,
    /// `None`: none that COMSOL can use.
    pub gpu: Option<GpuCard>,
    pub gpu_allowed: bool,
    pub disk: f64,
    pub disk_total: f64,
    pub disk_keep: u32,

    /// Where COMSOL is. Empty: it was not found.
    pub comsol: String,
    pub version: String,
    /// Where its jobs run.
    pub folder: String,

    pub online: bool,
    pub paused: bool,
    pub last_seen: f64,
    /// What the runner's own COMSOL runs use now.
    #[serde(rename = "use")]
    pub ours: Usage,
    /// One of them has the GPU.
    pub gpu_in_use: bool,
    /// What all other programs use now.
    pub others: Usage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GpuCard {
    pub name: String,
    pub memory: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub cores: f64,
    pub memory: f64,
}

impl Machine {
    /// Why it gets no new jobs, or an empty text.
    pub fn closed(&self, now: f64) -> String {
        if !self.online {
            format!("No connection since {}", crate::words::moment(self.last_seen, now))
        } else if self.paused {
            "Takes no new jobs".into()
        } else if self.disk < f64::from(self.disk_keep) {
            "Too little free disk".into()
        } else {
            String::new()
        }
    }
}
