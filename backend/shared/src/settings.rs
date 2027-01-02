use crate::queue::HoldReason;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Record {
        recording: Recording,
    },
    Change {
        machine: String,
        change: Change,
    },
    Helper {
        machine: String,
        connect: bool,
    },
    /// Local bridge only. The live queue must first obtain a one-use token.
    QuitHelper {
        token: String,
    },
}

/// Applies to every computer. Resource protection runs even when history is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    pub enabled: bool,
    pub interval: u8,
}

impl Default for Recording {
    fn default() -> Self {
        Self { enabled: true, interval: 5 }
    }
}

impl Recording {
    pub const INTERVALS: [u8; 3] = [2, 5, 10];

    pub fn validate(self) -> Result<Self, &'static str> {
        if Self::INTERVALS.contains(&self.interval) {
            Ok(self)
        } else {
            Err("Choose a sample interval of 2, 5 or 10 seconds.")
        }
    }
}

/// In increasing order of severity. Apply independently to physical RAM and Windows Commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pressure {
    Normal,
    Hold,
    Freeze,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ram {
    pub at_ms: i64,
    pub used_mb: u32,
    pub total_mb: u32,
    pub pressure: Pressure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub at_ms: i64,
    pub free_mb: u64,
    pub limit_mb: u64,
    pub pressure: Pressure,
}

/// A whole-device reading. Both CPU and GPU use the queue clock in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Utilization {
    pub at_ms: i64,
    pub percent: f64,
}

/// Live readings expire on the same schedule as a helper heartbeat.
pub fn recent(now: f64, seen_at: f64) -> bool {
    (now - seen_at).abs() < 15.
}

/// Compact wire form for history. Timestamp (ms), physical RAM used and total (MB), pressure.
pub type Sample = (i64, u32, u32, Pressure);

impl Ram {
    pub fn sample(self) -> Sample {
        (self.at_ms, self.used_mb, self.total_mb, self.pressure)
    }

    pub fn fraction(self) -> f64 {
        f64::from(self.used_mb) / f64::from(self.total_mb.max(1))
    }

    /// Always keep one real observation, including its original timestamp.
    pub fn severity(self) -> (Pressure, u64, i64) {
        (self.pressure, (self.fraction() * 1_000_000.).round() as u64, self.at_ms)
    }
}

impl From<Sample> for Ram {
    fn from((at_ms, used_mb, total_mb, pressure): Sample) -> Self {
        Self { at_ms, used_mb, total_mb, pressure }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HelperState {
    Draining,
    Stopped,
    Connecting,
    Closing,
    Failed,
}

impl HelperState {
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Draining => "Finishing current jobs before stopping the helper",
            Self::Stopped => "Helper stopped",
            Self::Connecting => "Connecting to the helper",
            Self::Closing => "Stopping the helper",
            Self::Failed => "Could not confirm the helper's status. Try reconnecting.",
        }
    }
}

/// A registered identity. Neither the address nor the display name identifies a helper.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub id: String,
    pub folder: String,
    pub replay: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub pin: Pin,
    /// Absent to start, present to finish a stop authorized over the attached link.
    pub stop: Option<String>,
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
    /// Stable across renames.
    pub id: String,
    pub name: String,
    /// What stands after `ssh`. `None`: this computer.
    pub address: Option<String>,
    pub system: String,
    pub chip: String,

    pub cores: u32,
    /// The most that COMSOL may use, as the next one.
    pub core_limit: u32,
    pub memory: u32,
    /// Actual capacity before rounding for the limits on the page.
    #[serde(default)]
    pub memory_mb: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram: Option<Ram>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<Commit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_load: Option<Utilization>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_load: Option<Utilization>,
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
    pub folder: String,

    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<HelperState>,
    pub paused: bool,
    pub last_seen: f64,
    /// What the runner's own COMSOL runs use now.
    #[serde(rename = "use")]
    pub ours: Usage,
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
    pub fn live_percent(&self, now: f64, sample: Option<Utilization>) -> Option<f64> {
        let sample = sample?;
        (self.online && recent(now, sample.at_ms as f64 / 1000.) && (0.0..=100.).contains(&sample.percent))
            .then_some(sample.percent)
    }

    pub fn live_ram(&self, now: f64) -> Option<Ram> {
        self.ram.filter(|sample| self.online && recent(now, sample.at_ms as f64 / 1000.))
    }

    pub fn hold(&self) -> Option<HoldReason> {
        if let Some(state) = self.helper {
            Some(HoldReason::Helper { state })
        } else if !self.online {
            Some(HoldReason::Offline)
        } else if self.paused {
            Some(HoldReason::Paused)
        } else if self.disk < f64::from(self.disk_keep) {
            Some(HoldReason::Disk { required: self.disk_keep, available: self.disk })
        } else {
            None
        }
    }

    /// Why it gets no new jobs, or an empty text.
    pub fn closed(&self, now: f64) -> String {
        match self.hold() {
            Some(HoldReason::Helper { state }) => state.description().into(),
            Some(HoldReason::Offline) => format!("No connection since {}", crate::words::moment(self.last_seen, now)),
            Some(HoldReason::Paused) => "Takes no new jobs".into(),
            Some(HoldReason::Disk { .. }) => "Too little free disk".into(),
            _ => String::new(),
        }
    }
}
