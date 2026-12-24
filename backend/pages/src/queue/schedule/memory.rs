//! Project real observations through the same time scale as the job clips.

use super::axis::Window;
use crate::shared::{Ram, RamReading, Sample};
use comsolq_shared::words;
use serde::Serialize;

const COLUMNS: usize = 72;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct RamBar {
    pub left: f64,
    pub width: f64,
    pub height: f64,
    pub reading: RamReading,
}

pub(super) fn bars(window: &Window, samples: &[Sample]) -> Vec<RamBar> {
    let mut peaks: [Option<Ram>; COLUMNS] = [None; COLUMNS];
    let (first, last) = (window.time(0.), window.time(1.));
    let start = samples.partition_point(|s| s.0 < first);
    let end = samples.partition_point(|s| s.0 <= last);
    for &sample in &samples[start..end] {
        let sample = Ram::from(sample);
        let at = window.at(sample.at_ms);
        let index = ((at * COLUMNS as f64) as usize).min(COLUMNS - 1);
        if peaks[index].is_none_or(|old| old.severity() < sample.severity()) {
            peaks[index] = Some(sample);
        }
    }
    // Preserve empty columns for a shared hover position, even across an offline period.
    let width = 1. / COLUMNS as f64;
    peaks
        .into_iter()
        .enumerate()
        .map(|(index, sample)| {
            let left = index as f64 * width;
            let time = sample.map_or_else(|| window.time(left + width / 2.), |r| r.at_ms);
            let label = words::stamp(time as f64 / 1000.)[11..].to_owned();
            RamBar { left, width, height: sample.map_or(0., Ram::fraction), reading: RamReading::new(label, sample) }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::schedule::{Axis, Look, Run};
    use crate::shared::{Pressure, Tone};

    #[test]
    fn memory_series_keeps_gaps_and_pressure_at_its_real_time() {
        let mut axis = Axis::default();
        axis.span(1);
        let (window, _) = axis.layout(std::iter::empty(), 100_000);
        let series = bars(
            window,
            &[
                (39_000, 1_024, 2_048, Pressure::Normal),
                (70_000, 3_072, 4_096, Pressure::Normal),
                (70_201, 2_048, 4_096, Pressure::Stop),
                (100_000, 2_048, 8_192, Pressure::Normal),
                (100_001, 8_192, 8_192, Pressure::Stop),
            ],
        );
        assert_eq!(series.len(), 72);
        assert_eq!(series.iter().filter(|bar| bar.height > 0.).count(), 2);
        assert_eq!(series[35].reading.usage, "No data");
        assert_eq!(series[36].height, 0.5);
        assert_eq!(series[36].reading.tone, Tone::Bad);
        assert_eq!(series[36].reading.usage, "2.0 / 4 GB");
        assert_eq!(series[71].reading.percent, "25%");
    }

    #[test]
    fn memory_series_tracks_runs_after_compression_zoom_and_pan() {
        let run = |start, end| Run {
            job: None,
            record: None,
            key: "J1".into(),
            start,
            end,
            cores: 1,
            look: Look::Done,
            offline: false,
            matches: true,
            slots: vec![],
        };
        let runs = [run(10_000, 20_000), run(90_000, 100_000)];
        let mut axis = Axis::default();
        axis.compress_idle = true;
        let samples = [(15_000, 100, 200, Pressure::Normal), (95_000, 180, 200, Pressure::Hold)];
        for step in 0..3 {
            match step {
                1 => axis.zoom(1., true),
                2 => axis.pan(false),
                _ => {}
            }
            let (window, _) = axis.layout(runs.iter(), 100_000);
            let series = bars(window, &samples);
            let marks = series.iter().filter(|b| b.height > 0.).count();
            let mut visible = 0;
            for sample in samples {
                if let Some((x, _)) = window.clip(sample.0, sample.0) {
                    visible += 1;
                    let index = ((x * 72.) as usize).min(71);
                    assert_eq!(series[index].height, Ram::from(sample).fraction());
                }
            }
            assert!(visible > 0);
            assert_eq!(marks, visible);
        }
    }
}
