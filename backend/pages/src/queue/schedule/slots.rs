//! A slot holds disjoint half-open time intervals. Restore all known pieces first
//! so that loading earlier pages cannot move a run already on the screen.

use super::{Look, Run, SlotMark, Track};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

pub(super) type Bands = Vec<Range<u32>>;

#[derive(Debug, Default)]
pub(super) struct Assignments {
    runs: HashMap<(String, i64), Bands>,
}

impl Assignments {
    pub(super) fn place(&mut self, tracks: &mut [Track<'_>]) {
        let mut previous = std::mem::take(&mut self.runs);
        for track in tracks {
            track.runs.sort_unstable_by(|a, b| a.start.cmp(&b.start).then_with(|| a.key.cmp(&b.key)));
            let mut slots = Slots::default();
            for run in &mut track.runs {
                if let Some(bands) = previous.remove(&run.identity())
                    && bands.iter().map(|b| b.end - b.start).sum::<u32>() == run.cores
                    && bands.iter().cloned().flatten().all(|slot| slots.free(slot, run))
                {
                    run.slots = bands;
                    slots.reserve(run);
                }
            }
            for run in &mut track.runs {
                if run.slots.is_empty() {
                    run.slots = slots.allocate(run, track.lane.rows);
                    slots.reserve(run);
                }
                self.runs.insert(run.identity(), run.slots.clone());
            }
            track.lane.rows = track.limit.unwrap_or_else(|| track.lane.rows.max(slots.rows.len() as u32));
        }
    }
}

impl Run<'_> {
    fn identity(&self) -> (String, i64) {
        // The UI key of a local run changes when it leaves the recent jobs.
        let local = self.record.filter(|r| {
            r.source.is_empty()
                || r.source.strip_prefix("Attempt ").is_some_and(|n| n.parse::<u32>().is_ok_and(|v| v > 0))
        });
        let id = local.map_or(&self.key, |r| &r.id);
        (id.clone(), self.start)
    }

    fn until(&self) -> i64 {
        // A start at the current instant still owns its slots. Its plotted width stays zero.
        if self.look == Look::Running { self.end + 1 } else { self.end.max(self.start + 1) }
    }
}

#[derive(Default)]
struct Slots {
    rows: Vec<BTreeMap<i64, i64>>,
}

impl Slots {
    fn free(&self, slot: u32, run: &Run<'_>) -> bool {
        self.rows
            .get(slot as usize)
            .and_then(|row| row.range(..run.until()).next_back())
            .is_none_or(|(_, &end)| end <= run.start)
    }

    fn reserve(&mut self, run: &Run<'_>) {
        for band in &run.slots {
            if band.end as usize > self.rows.len() {
                self.rows.resize_with(band.end as usize, BTreeMap::new);
            }
            for row in &mut self.rows[band.start as usize..band.end as usize] {
                row.insert(run.start, run.until());
            }
        }
    }

    /// Prefer one contiguous band. When it will not fit, use every free fragment
    /// before adding rows for any excess over the reported physical capacity.
    fn allocate(&self, run: &Run<'_>, physical: u32) -> Bands {
        let rows = physical.max(self.rows.len() as u32);
        let mut bands = Bands::new();
        let mut remaining = run.cores;
        let mut start = 0;
        for row in 0..=rows {
            if row < rows && self.free(row, run) {
                continue;
            }
            let length = row - start;
            if length >= run.cores {
                return std::iter::once(start..start + run.cores).collect();
            }
            let take = length.min(remaining);
            if take > 0 {
                bands.push(start..start + take);
                remaining -= take;
            }
            start = row + 1;
        }
        if remaining > 0 {
            match bands.last_mut() {
                Some(last) if last.end == rows => last.end += remaining,
                _ => bands.push(rows..rows + remaining),
            }
        }
        bands
    }
}

pub(super) fn label(bands: &Bands) -> String {
    let parts: Vec<_> = bands
        .iter()
        .map(|b| if b.end == b.start + 1 { b.end.to_string() } else { format!("{}–{}", b.start + 1, b.end) })
        .collect();
    let word = if bands.len() == 1 && bands[0].len() == 1 { "Slot" } else { "Slots" };
    format!("{word} {}", parts.join(", "))
}

pub(super) fn marks(rows: u32) -> Vec<SlotMark> {
    let last = rows - 1;
    let mark = |row| SlotMark { row, text: (row + 1).to_string() };
    // The window checks room above the last number at the current drag height.
    (0..last).step_by(4).chain([last]).map(mark).collect()
}
