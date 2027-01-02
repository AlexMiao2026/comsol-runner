//! One failed placement. Memory, disk and Windows commit space are in GB.
use crate::State;
use crate::settings::HelperState;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub machine: String,
    pub gpu: bool,
    #[serde(flatten)]
    pub reason: HoldReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocking_job: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "camelCase")]
pub enum HoldReason {
    Offline,
    Helper { state: HelperState },
    Paused,
    NoComsol,
    Python { detail: String },
    Disk { required: u32, available: f64 },
    Pressure { required: f64, available: f64 },
    CoreLimit { required: u32, available: u32, limit: u32 },
    MemoryLimit { required: u32, available: u32, limit: u32 },
    Cores { required: u32, available: u32 },
    Memory { required: u32, available: u32 },
    CommitUnavailable,
    Commit { required: f64, available: f64 },
    GpuMemory { required: f64, available: f64 },
    GpuBusy { required: u32, available: u32 },
    GpuDisabled,
    GpuUnavailable,
    GpuFailed,
    ExperimentBusy,
    NoRoom,
}

impl HoldReason {
    /// Live capacity comes before configuration problems and unreachable computers.
    fn rank(&self) -> u8 {
        match self {
            Self::GpuBusy { .. } | Self::ExperimentBusy => 0,
            Self::CoreLimit { .. } | Self::Cores { .. } => 1,
            Self::MemoryLimit { .. } | Self::Memory { .. } => 2,
            Self::CommitUnavailable | Self::Commit { .. } => 3,
            Self::GpuMemory { .. } => 4,
            Self::Pressure { .. } => 5,
            Self::Disk { .. } => 6,
            Self::Paused => 7,
            Self::NoComsol | Self::Python { .. } | Self::NoRoom => 8,
            Self::Helper { .. } => 9,
            Self::Offline => 10,
            Self::GpuDisabled | Self::GpuFailed | Self::GpuUnavailable => 11,
        }
    }

    pub(super) fn without_sample(&self) -> Self {
        let mut reason = self.clone();
        match &mut reason {
            Self::CoreLimit { available, .. }
            | Self::MemoryLimit { available, .. }
            | Self::Cores { available, .. }
            | Self::Memory { available, .. }
            | Self::GpuBusy { available, .. } => {
                *available = 0;
            }
            Self::Disk { available, .. }
            | Self::Pressure { available, .. }
            | Self::Commit { available, .. }
            | Self::GpuMemory { available, .. } => *available = 0.,
            _ => {}
        }
        reason
    }

    pub fn summary(&self, name: &str) -> String {
        match self {
            Self::Offline => format!("{name} is offline."),
            Self::Helper { state } => format!("{name} · {}", state.description()),
            Self::Paused => format!("{name} takes no new jobs."),
            Self::Python { detail } => format!("{name} · {detail}"),
            Self::NoComsol => format!("COMSOL was not found on {name}."),
            Self::Disk { .. } => format!("Too little free disk on {name}."),
            Self::Pressure { .. } => format!("RAM use exceeds the Hold threshold on {name}."),
            Self::CoreLimit { limit, .. } => format!("The core limit on {name} is {limit}."),
            Self::MemoryLimit { limit, .. } => format!("The memory limit on {name} is {limit} GB."),
            Self::Cores { .. } => format!("Waiting for cores on {name}."),
            Self::Memory { .. } => format!("Waiting for memory on {name}."),
            Self::CommitUnavailable => format!("Windows Commit data unavailable on {name}."),
            Self::Commit { .. } => format!("Waiting for Windows Commit headroom on {name}."),
            Self::GpuMemory { .. } => format!("Not enough GPU memory on {name}."),
            Self::GpuBusy { .. } => format!("Waiting for the GPU on {name}."),
            Self::GpuDisabled => format!("GPU use is turned off on {name}."),
            Self::GpuUnavailable => format!("The GPU is unavailable on {name} for this job."),
            Self::GpuFailed => format!("A previous run ran out of GPU memory. GPU use is blocked on {name}."),
            Self::ExperimentBusy => format!("This experiment is already booked on {name}."),
            Self::NoRoom => format!("No room on {name}."),
        }
    }
}

impl Hold {
    pub fn key(&self) -> (u8, &str, bool) {
        (self.reason.rank(), &self.machine, !self.gpu)
    }

    pub fn detail(&self, state: &State) -> String {
        use HoldReason::*;
        let name = state.machine(&self.machine).map_or(self.machine.as_str(), |m| &m.name);
        let device = if self.gpu { "GPU" } else { "CPU" };
        let prefix = format!("{name} · {device}");
        let gb = |required: f64, available: f64, what: &str| {
            let number = |n: f64| ((n * 100.).round() / 100.).to_string();
            let (need, free) = (number(required), number(available));
            if need == free {
                format!("{prefix} needs {required} GB of {what}. {available} GB available.")
            } else {
                format!("{prefix} needs {need} GB of {what}. {free} GB available.")
            }
        };
        match self.reason {
            CoreLimit { required, available, limit } => {
                format!(
                    "{prefix} needs {}. Limit {limit}, {available} available.",
                    crate::words::plural(required, "core")
                )
            }
            MemoryLimit { required, available, limit } => {
                format!("{prefix} needs {required} GB of memory. Limit {limit} GB, {available} GB available.")
            }
            Cores { required, available } => {
                format!("{prefix} needs {}. {available} available.", crate::words::plural(required, "core"))
            }
            Memory { required, available } => gb(required.into(), available.into(), "memory"),
            CommitUnavailable => format!("{prefix} · Windows Commit data unavailable."),
            Commit { required, available } => gb(required, available, "Windows Commit space"),
            GpuMemory { required, available } => gb(required, available, "GPU memory"),
            Disk { required, available } => gb(required.into(), available, "free disk space"),
            Pressure { required, available } => gb(required, available, "free RAM at the Hold threshold"),
            GpuBusy { .. } => match &self.blocking_job {
                Some(id) => format!("{prefix} is in use by {id}."),
                None => format!("{prefix} is in use."),
            },
            Offline => format!("{name} · Offline. Capacity unknown."),
            Helper { state } => format!("{prefix} · {}", state.description()),
            Paused => format!("{prefix} takes no new jobs."),
            Python { ref detail } => format!("{prefix} · {detail}"),
            NoComsol => format!("{prefix} · COMSOL was not found."),
            GpuDisabled => format!("{prefix} use is turned off."),
            GpuUnavailable => format!("{name} · No suitable GPU."),
            GpuFailed => format!("{prefix} ran out of GPU memory on a previous attempt."),
            ExperimentBusy => format!("Another run of this experiment is booked on {name}."),
            NoRoom => format!("{prefix} has no room for this job."),
        }
    }
}
