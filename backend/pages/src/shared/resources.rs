//! Whole-device use, independent of the limits for COMSOL.

use super::{Remark, System, Tone, closed_tone};
use comsolq_shared::settings::Machine;
use comsolq_shared::{State, words};
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ResourceUsage {
    pub online: bool,
    pub status: Option<Remark>,
    pub disk_free: String,
    pub disk_total: String,
    pub disk_fill: f64,
    pub ram_free: String,
    pub commit_free: Option<Remark>,
    pub commit_total: String,
    pub commit_status: String,
    pub recording_summary: String,
    pub hardware: String,
    pub version: String,
    pub breakdown: Vec<UsageRow>,
    pub cpu: String,
    pub cpu_fill: f64,
    /// Absent on computers without a GPU that COMSOL can use.
    pub gpu: Option<String>,
    pub gpu_fill: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct UsageRow {
    pub name: String,
    pub jobs: String,
    pub others: String,
    pub limit: String,
}

pub fn resources(state: &State, machine: &Machine) -> ResourceUsage {
    let meter = |sample| match machine.live_percent(state.now, sample) {
        Some(percent) => (format!("{percent:.0}%"), percent / 100.),
        None => ("—".into(), 0.),
    };
    let (cpu, cpu_fill) = meter(machine.cpu_load);
    let (gpu, gpu_fill) = match machine.gpu {
        Some(_) => {
            let (text, fill) = meter(machine.gpu_load);
            (Some(text), fill)
        }
        None => (None, 0.),
    };
    let recording = machine.recording;
    let disk = machine.online && machine.disk_total > 0.;
    let ram = machine.live_ram(state.now);
    let commit = machine.live_commit(state.now);
    let hardware = words::listed([
        &*machine.chip,
        &words::plural(machine.cores, "core"),
        machine.gpu.as_ref().map_or("", |g| &g.name),
        &machine.system,
    ]);
    let status = match machine.hold() {
        Some(comsolq_shared::queue::HoldReason::Offline) => "Offline",
        Some(comsolq_shared::queue::HoldReason::Disk { .. }) => "Low disk",
        Some(comsolq_shared::queue::HoldReason::Paused) => "Paused",
        Some(_) if !machine.online => "Offline",
        Some(_) => "Busy",
        None if machine.version.is_empty() => "No COMSOL",
        None => "Ready",
    };
    let tone = if machine.hold().is_some() {
        closed_tone(machine)
    } else if machine.version.is_empty() {
        Tone::Bad
    } else {
        Tone::Good
    };
    let (commit_status, commit_tone) = commit.map_or(("—", Tone::Plain), |c| super::memory::pressure(c.pressure));
    let breakdown = if machine.online {
        let cores = |n: f64| format!("{n:.1}");
        vec![
            UsageRow {
                name: "Cores".into(),
                jobs: cores(machine.ours.cores),
                others: cores(machine.others.cores),
                limit: machine.core_limit.to_string(),
            },
            UsageRow {
                name: "RAM".into(),
                jobs: words::gb(machine.ours.memory),
                others: words::gb(machine.others.memory),
                limit: words::gb(machine.memory_limit.into()),
            },
        ]
    } else {
        vec![]
    };
    ResourceUsage {
        cpu,
        cpu_fill,
        gpu,
        gpu_fill,
        hardware,
        breakdown,
        online: machine.online,
        version: if machine.version.is_empty() {
            "COMSOL unavailable".into()
        } else {
            format!("COMSOL {}", machine.version)
        },
        status: Some(Remark { text: status.into(), tone }),
        recording_summary: if recording.enabled {
            format!("Recording every {} s", recording.interval)
        } else {
            "Recording paused".into()
        },
        disk_free: if disk { words::gb(machine.disk) } else { "—".into() },
        disk_total: if disk { words::gb(machine.disk_total) } else { "—".into() },
        disk_fill: if disk { (machine.disk / machine.disk_total).clamp(0., 1.) } else { 0. },
        ram_free: ram.map_or_else(
            || "No data".into(),
            |r| {
                format!(
                    "{} free of {}",
                    words::gb(f64::from(r.total_mb.saturating_sub(r.used_mb)) / 1024.),
                    words::gb(f64::from(r.total_mb) / 1024.)
                )
            },
        ),
        commit_free: (System::of(&machine.system) == System::Windows).then(|| Remark {
            text: commit.map_or_else(|| "—".into(), |c| words::gb(c.free_mb as f64 / 1024.)),
            tone: commit_tone,
        }),
        commit_total: commit.map_or_else(|| "—".into(), |c| words::gb(c.limit_mb as f64 / 1024.)),
        commit_status: commit_status.into(),
    }
}
