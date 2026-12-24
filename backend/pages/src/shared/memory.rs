//! The current reading and historical bars use the same units and words.

use super::Tone;
use comsolq_shared::settings::{Pressure, Ram};
use comsolq_shared::{State, words};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct RamReading {
    pub label: String,
    pub usage: String,
    pub percent: String,
    pub pressure: String,
    pub tone: Tone,
    pub about: String,
}

pub fn ram(state: &State, id: &str) -> RamReading {
    let sample = state.machine(id).filter(|m| m.online).and_then(|m| m.ram);
    RamReading::new("RAM".into(), sample)
}

impl RamReading {
    pub(crate) fn new(label: String, sample: Option<Ram>) -> Self {
        let Some(sample) = sample else {
            return Self {
                about: format!("{label} · No data"),
                label,
                usage: "No data".into(),
                percent: "—".into(),
                pressure: String::new(),
                tone: Tone::Plain,
            };
        };
        let (pressure, tone) = match sample.pressure {
            Pressure::Normal => ("Normal", Tone::Good),
            Pressure::Hold => ("High", Tone::Warn),
            Pressure::Freeze => ("Very high", Tone::Warn),
            Pressure::Stop => ("Critical", Tone::Bad),
        };
        let when = words::stamp(sample.at_ms as f64 / 1000.);
        let total = words::gb(f64::from(sample.total_mb) / 1024.);
        let usage = format!("{:.1} / {total}", f64::from(sample.used_mb) / 1024.);
        let percent = format!("{:.0}%", sample.fraction() * 100.);
        let about = format!("{when} · {usage} used ({percent}) · {pressure} pressure");
        Self { label, usage, percent, pressure: pressure.into(), tone, about }
    }
}
