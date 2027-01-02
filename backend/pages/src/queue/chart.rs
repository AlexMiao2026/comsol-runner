//! The history list has an offset. The chart has a time window and its own bounded reads.
use comsolq_shared::queue::{Request as Queue, RunRecord, Timeline};
use comsolq_shared::{Answer, Request};
use serde::Deserialize;

#[derive(Debug, Default)]
pub(super) struct Chart {
    pub periods: Option<Vec<(i64, i64)>>,
    watch: Option<Timeline>,
    pub runs: Vec<RunRecord>,
    covered: Option<(i64, i64)>,
    loading: Option<Load>,
    pending: Option<Queue>,
    failed: Option<Queue>,
}

#[derive(Debug)]
struct Load {
    bounds: (i64, i64),
    runs: Vec<RunRecord>,
}

#[derive(Deserialize)]
struct Chunk {
    runs: Vec<RunRecord>,
    more: bool,
}

impl Chart {
    pub fn refresh(&mut self, recent: &Timeline) {
        if self.watch.as_ref() == Some(recent) {
            return;
        }
        if let Some(old) = &self.watch {
            // A normal watch update adds a prefix. A clear, import or missed page needs a new index.
            let added = recent.total.saturating_sub(old.total) as usize;
            if added == 0 || added >= recent.runs.len() || !old.runs.starts_with(&recent.runs[added..]) {
                *self = Self::default();
            } else {
                for run in &recent.runs[..added] {
                    if let Some(start) = run.start_ms
                        && let Some(periods) = &mut self.periods
                    {
                        let first = periods.partition_point(|&(_, end)| end < start);
                        let last = periods.partition_point(|&(begin, _)| begin <= run.end_ms);
                        let merged = periods[first..last]
                            .iter()
                            .fold((start, run.end_ms), |(a, b), &(c, d)| (a.min(c), b.max(d)));
                        periods.splice(first..last, [merged]);
                    }
                }
                // Keep runs that just left the watch until the next range replaces them.
                if let Some((from, until)) = self.covered {
                    for run in old.runs.iter().rev().take(added) {
                        if run.end_ms >= from
                            && run.start_ms.is_some_and(|start| start <= until)
                            && !self.runs.iter().any(|r| r.source == run.source && r.id == run.id)
                        {
                            self.runs.push(run.clone());
                        }
                    }
                }
            }
        }
        self.watch = Some(recent.clone());
        self.failed = None;
    }

    pub fn request(&mut self, (from, until): (i64, i64)) -> Option<Request> {
        if self.pending.is_some() {
            return None;
        }
        let request = if self.periods.is_none() {
            Queue::TimelinePeriods
        } else {
            let covers = |(a, b)| a <= from && until <= b;
            if self.covered.is_some_and(covers) {
                self.loading = None;
                return None;
            }
            if self.loading.as_ref().is_none_or(|load| !covers(load.bounds)) {
                self.loading = Some(Load { bounds: (from, until), runs: vec![] });
            }
            let load = self.loading.as_ref()?;
            Queue::TimelineRange { from_ms: load.bounds.0, until_ms: load.bounds.1, offset: load.runs.len() as u64 }
        };
        if self.failed.as_ref() == Some(&request) {
            return None;
        }
        self.pending = Some(request.clone());
        Some(request.into())
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Queue(q @ (Queue::TimelinePeriods | Queue::TimelineRange { .. })) = request else {
            return false;
        };
        if self.pending.as_ref() != Some(q) {
            return true;
        }
        self.failed = self.pending.take();
        let Answer::Report(report) = answer else { return false };
        if report.code != 0 {
            return false;
        }
        if matches!(q, Queue::TimelinePeriods) {
            let Ok(periods) = Vec::deserialize(&report.data) else { return false };
            self.periods = Some(periods);
        } else {
            let Some(load) = &mut self.loading else { return false };
            let Ok(chunk) = Chunk::deserialize(&report.data) else { return false };
            load.runs.extend(chunk.runs);
            // Keep the last complete picture on screen while a large window is arriving.
            if !chunk.more {
                self.covered = Some(load.bounds);
                self.runs = std::mem::take(&mut load.runs);
                self.loading = None;
            }
        }
        self.failed = None;
        true
    }
}
