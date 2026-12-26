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
    let sample = state.machine(id).and_then(|m| m.live_ram(state.now));
    RamReading::new("RAM".into(), sample)
}

impl RamReading {
    pub(crate) fn new(label: String, sample: Option<Ram>) -> Self {
        Self::reading(label, sample, None)
    }

    pub(crate) fn history(center: i64, sample: Option<Ram>) -> Self {
        let Some(sample) = sample else {
            return Self::new(words::clock_seconds(center as f64 / 1000.), None);
        };
        // The tooltip already includes the local time printed beside the chart.
        let when = words::stamp(sample.at_ms as f64 / 1000.);
        let label = when.rsplit_once(' ').unwrap().1.to_owned();
        Self::reading(label, Some(sample), Some(when))
    }

    fn reading(label: String, sample: Option<Ram>, when: Option<String>) -> Self {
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
        let when = when.unwrap_or_else(|| words::stamp(sample.at_ms as f64 / 1000.));
        let total = words::gb(f64::from(sample.total_mb) / 1024.);
        let usage = format!("{:.1} / {total}", f64::from(sample.used_mb) / 1024.);
        let percent = format!("{:.0}%", sample.fraction() * 100.);
        let about = format!("{when} · {usage} used ({percent}) · {pressure} pressure");
        Self { label, usage, percent, pressure: pressure.into(), tone, about }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_history_keeps_local_time_down_to_the_second() {
        for ms in [0, 86_399_000, 1_800_021_374_694] {
            let bar = RamReading::history(ms, None);
            let stamp = words::stamp(ms as f64 / 1000.);
            assert!(stamp.ends_with(&bar.label));
            assert_eq!(bar.about, format!("{} · No data", bar.label));
        }
    }
}
