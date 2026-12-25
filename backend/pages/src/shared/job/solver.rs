//! A script can report cumulative sample counts and elapsed milliseconds after each batch.

use comsolq_shared::words;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SolverChart {
    pub cursor: u32,
    pub samples: String,
    pub batches: String,
    /// Vertical tick labels, from top to bottom.
    pub times: Vec<String>,
    pub counts: Vec<String>,
    pub points: Vec<SolverPoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SolverPoint {
    pub x: f64,
    /// Horizontal tick, empty between labelled batches.
    pub tick: String,
    /// Fractions of the chart height measured from the bottom.
    pub time: f64,
    pub count: f64,
    pub time_label: String,
    pub count_label: String,
}

fn reading(text: &str) -> Option<(u32, u64)> {
    let (count, elapsed) = text.strip_suffix(" ms")?.split_once(" in ")?;
    Some((count.parse().ok()?, elapsed.parse().ok()?))
}

impl SolverChart {
    pub(crate) fn from_log(lines: &[String]) -> Option<Self> {
        let mut readings = Vec::new();
        for line in lines {
            let line = line.trim();
            if matches!(line, "script.log" | "batch.log") {
                readings.clear();
            }
            let Some(text) = line.strip_prefix("[samples] ") else { continue };
            let Some((count, elapsed)) = reading(text) else {
                // Do not time an interval across a missing measurement.
                readings.clear();
                continue;
            };
            if let Some(&(previous, ms)) = readings.last() {
                if (count, elapsed) == (previous, ms) {
                    continue;
                }
                if count <= previous || elapsed <= ms {
                    readings.clear();
                }
            }
            readings.push((count, elapsed));
        }

        // Show returns a tail limited by both bytes and lines. The first line has
        // no known predecessor. Use it only as a baseline, even for a short log.
        if readings.len() < 3 {
            return None;
        }
        let last = readings.len() - 2;
        let first = if readings[0].0 == 0 { 1 } else { 2 };
        let batches = last + first;
        let total = readings.last()?.0;
        let max_ms = readings.windows(2).map(|pair| pair[1].1 - pair[0].1).max()?;
        let seconds = (max_ms as f64 / 2000.0).ceil() * 2.0;
        let step = if total > 200 { 200 } else { 2 };
        let ceiling = i64::from(total.div_ceil(step)) * i64::from(step);
        let ticks = [0, (last + 1) / 3, (2 * last + 1) / 3, last];
        let points = readings
            .windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let (count, ms) = pair[1];
                let duration = (ms - pair[0].1) as f64 / 1000.0;
                let batch = i + first;
                SolverPoint {
                    x: i as f64 / last as f64,
                    tick: if ticks.contains(&i) { batch.to_string() } else { String::new() },
                    time: duration / seconds,
                    count: f64::from(count) / ceiling as f64,
                    time_label: format!("Batch {batch} · {duration:.3}s"),
                    count_label: format!("Batch {batch} · {}", words::grouped(count.into())),
                }
            })
            .collect();
        Some(Self {
            cursor: (last * 2 / 3) as u32,
            samples: words::grouped(total.into()),
            batches: format!("{batches} logged batches"),
            times: vec![format!("{seconds}s"), format!("{}s", seconds / 2.0), "0s".into()],
            counts: vec![words::grouped(ceiling), words::grouped(ceiling / 2), "0".into()],
            points,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(lines: &[&str]) -> Option<SolverChart> {
        SolverChart::from_log(&lines.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn log_tail_only_times_observed_intervals() {
        let solver = chart(&[
            "script.log",
            "[samples] 1288 in 678389 ms",
            "[percent] 98",
            "[samples] 1296 in 682292 ms",
            "[samples] 1304 in 686267 ms",
            "[percent] 99",
            "[samples] 1312 in 690215 ms",
            "ALL DONE",
        ])
        .unwrap();
        assert_eq!(solver.samples, "1,312");
        assert_eq!(solver.batches, "4 logged batches");
        assert_eq!(solver.times, ["4s", "2s", "0s"]);
        assert_eq!(solver.points.len(), 3);
        assert_eq!(solver.points[0].time_label, "Batch 2 · 3.903s");
        assert_eq!(solver.points[2].count_label, "Batch 4 · 1,312");
        assert!(solver.points.iter().all(|p| p.time <= 1.0 && p.count <= 1.0));
    }

    #[test]
    fn use_only_the_last_contiguous_run() {
        let solver = chart(&[
            "[samples] 12 in 700 ms",
            "[samples] 20 in 820 ms",
            "[samples] 0 in 0 ms",
            "[samples] 3 in 20 ms",
            "[samples] 3 in 20 ms",
            "[samples] 17 in 50 ms",
        ])
        .unwrap();
        assert_eq!(solver.batches, "2 logged batches");
        assert_eq!(solver.points[0].time_label, "Batch 1 · 0.020s");
        assert_eq!(solver.points[1].count_label, "Batch 2 · 17");
        for invalid in ["[samples] 4 in 900 ms", "[samples] 15 in 500 ms", "[samples] invalid", "script.log"] {
            assert!(chart(&["[samples] 4 in 400 ms", "[samples] 12 in 500 ms", invalid]).is_none());
        }
        assert!(chart(&["[percent] 100", "ALL DONE"]).is_none());
    }
}
