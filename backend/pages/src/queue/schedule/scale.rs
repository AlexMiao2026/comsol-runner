//! Elapsed milliseconds on the shared axis. Only a gap where every computer
//! is idle changes scale. Its interior is linear so a pointer still names a time.

use super::Run;

pub(super) const MIN_WINDOW: f64 = 10.0;

#[derive(Debug)]
pub(super) struct Scale {
    first: i64,
    pub fit: f64,
    pub has_idle: bool,
    pub gaps: Vec<Idle>,
    band: f64,
}

#[derive(Debug)]
pub(super) struct Idle {
    pub start: i64,
    pub end: i64,
    left: f64,
}

impl Scale {
    pub fn new<'a>(runs: impl Iterator<Item = &'a Run<'a>>, now: i64, compress: bool, width: i64, pixels: f64) -> Self {
        let mut first = now;
        let mut intervals = Vec::new();
        let mut empty = true;
        for run in runs.filter(|run| run.start <= now) {
            empty = false;
            first = first.min(run.start);
            if compress {
                intervals.push((run.start, run.end));
            }
        }
        // The final point counts time since the last run, even when no jobs remain.
        let mut idle = Vec::new();
        let mut until = first;
        intervals.sort_unstable();
        for (start, end) in intervals.into_iter().chain(compress.then_some((now, now))) {
            if start > until {
                idle.push((until, start));
            }
            until = until.max(end);
        }
        if idle.is_empty() {
            let fit = if empty { 3_600_000.0 } else { ((now - first) as f64).max(MIN_WINDOW) };
            return Self { first, fit, has_idle: false, gaps: Vec::new(), band: 0.0 };
        }

        let lengths: Vec<_> = idle.iter().map(|(start, end)| end - start).collect();
        let busy = (now - first - lengths.iter().sum::<i64>()) as f64;
        let fraction = (20.0 / pixels).min(0.025);
        // Instantaneous starts alone have no busy time to scale against.
        let budget = if busy == 0.0 { MIN_WINDOW } else { busy };
        let cap = (budget * fraction).min(shared_cap(lengths, budget / 4.0));
        let band = if width == 0 { cap } else { cap.min(width as f64 * fraction) };
        let mut fit = busy;
        let mut gaps = Vec::new();
        let mut removed = 0;
        for (start, end) in idle {
            let length = end - start;
            fit += (length as f64).min(cap);
            if length as f64 > band {
                let left = (start - first - removed) as f64 + gaps.len() as f64 * band;
                gaps.push(Idle { start, end, left });
                removed += length;
            }
        }
        if busy == 0.0 {
            fit = MIN_WINDOW;
        }
        Self { first, fit, has_idle: true, gaps, band }
    }

    pub fn project(&self, time: i64) -> f64 {
        let index = self.gaps.partition_point(|gap| gap.start <= time);
        let Some(gap) = self.gaps[..index].last() else { return (time - self.first) as f64 };
        if time >= gap.end {
            gap.left + self.band + (time - gap.end) as f64
        } else {
            gap.left + self.band * (time - gap.start) as f64 / (gap.end - gap.start) as f64
        }
    }

    pub fn restore(&self, position: f64) -> i64 {
        let index = self.gaps.partition_point(|gap| gap.left <= position);
        let Some(gap) = self.gaps[..index].last() else { return self.first + position.round() as i64 };
        let within = position - gap.left;
        if position >= gap.left + self.band {
            gap.end + (within - self.band).round() as i64
        } else {
            gap.start + (within / self.band * (gap.end - gap.start) as f64).round() as i64
        }
    }
}

// If all gaps together used a quarter of busy time, they would fill a fifth
// of the chart. Charge short gaps at their real lengths and share the rest.
fn shared_cap(mut lengths: Vec<i64>, mut remaining: f64) -> f64 {
    lengths.sort_unstable();
    for (index, &length) in lengths.iter().enumerate() {
        let share = remaining / (lengths.len() - index) as f64;
        if length as f64 >= share {
            return share;
        }
        remaining -= length as f64;
    }
    f64::INFINITY
}
