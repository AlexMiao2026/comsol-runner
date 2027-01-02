//! One ordered list for both windows, independent of job filters and the current plot height.

use super::Lane;
use crate::shared::{Machine, Remark, Tone};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum MeterKind {
    Cpu,
    Ram,
    Disk,
    Gpu,
    Commit,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct LaneMeter {
    pub kind: MeterKind,
    pub label: String,
    pub value: String,
    pub fill: f64,
    pub caption: String,
    pub pressure: Remark,
    pub min_height: u32,
}

// Display hints only. Processor load does not change dispatch or memory protection.
fn load(sample: Option<f64>) -> Remark {
    match sample {
        None => Remark { text: "—".into(), tone: Tone::Plain },
        Some(percent) if percent >= 90. => Remark { text: "High".into(), tone: Tone::Warn },
        Some(_) => Remark { text: "Normal".into(), tone: Tone::Good },
    }
}

pub(super) fn readings(lane: &Lane, machine: &Machine, now: f64, booked: u64) -> Vec<LaneMeter> {
    let r = &lane.resources;
    let mut meters = Vec::with_capacity(5);
    let mut push = |kind, label, value, fill, caption, pressure| {
        // The header takes 18 pixels. Two complete meters fit in the smallest 100-pixel plot.
        let min_height = 18 + 41 * (meters.len() as u32 + 1);
        meters.push(LaneMeter { kind, label, value, fill, caption, pressure, min_height });
    };
    let cpu = machine.live_percent(now, machine.cpu_load);
    let cores = machine.cores;
    let used = cpu.map_or_else(|| "—".into(), |p| format!("{:.1}", p * f64::from(cores) / 100.));
    push(
        MeterKind::Cpu,
        format!("CPU {}", r.cpu),
        format!("{used} / {cores} cores"),
        r.cpu_fill,
        format!("{booked} booked"),
        load(cpu),
    );
    let ram = &lane.ram;
    push(
        MeterKind::Ram,
        "RAM".into(),
        ram.usage.clone(),
        lane.ram_fill,
        "RAM pressure".into(),
        Remark { text: if ram.pressure.is_empty() { "—".into() } else { ram.pressure.clone() }, tone: ram.tone },
    );
    let disk = machine.disk_total > 0.;
    let pressure = if !disk {
        Remark { text: "—".into(), tone: Tone::Plain }
    } else if machine.disk < f64::from(machine.disk_keep) {
        Remark { text: "High".into(), tone: Tone::Warn }
    } else {
        Remark { text: "Normal".into(), tone: Tone::Good }
    };
    push(
        MeterKind::Disk,
        "Disk free".into(),
        r.disk_free.clone(),
        if disk { 1. - r.disk_fill } else { 0. },
        "Disk pressure".into(),
        pressure,
    );
    if let Some(gpu) = &r.gpu {
        push(
            MeterKind::Gpu,
            "GPU".into(),
            gpu.clone(),
            r.gpu_fill,
            "GPU pressure".into(),
            load(machine.live_percent(now, machine.gpu_load)),
        );
    }
    if let Some(free) = &r.commit_free {
        let fill = machine
            .live_commit(now)
            .filter(|c| c.limit_mb > 0)
            .map_or(0., |c| 1. - c.free_mb as f64 / c.limit_mb as f64);
        push(
            MeterKind::Commit,
            "Commit free".into(),
            free.text.clone(),
            fill.clamp(0., 1.),
            "Commit pressure".into(),
            Remark { text: r.commit_status.clone(), tone: free.tone },
        );
    }
    meters
}
