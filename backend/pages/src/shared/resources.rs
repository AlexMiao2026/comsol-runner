//! Whole-device use, independent of the limits for COMSOL.

use comsolq_shared::State;
use comsolq_shared::settings::Machine;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ResourceUsage {
    pub cpu: String,
    pub cpu_fill: f64,
    /// Absent on computers without a GPU that COMSOL can use.
    pub gpu: Option<String>,
    pub gpu_fill: f64,
}

impl Default for ResourceUsage {
    fn default() -> Self {
        Self { cpu: "—".into(), cpu_fill: 0., gpu: None, gpu_fill: 0. }
    }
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
    ResourceUsage { cpu, cpu_fill, gpu, gpu_fill }
}
