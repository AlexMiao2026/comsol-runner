//! A slot holds disjoint half-open time intervals. Restore all known pieces first
//! so that loading earlier pages cannot move a run already on the screen.

use super::{Lane, Look, Run, SlotMark, Track};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

pub(super) type Bands = Vec<Range<u32>>;

#[derive(Debug, Default)]
pub(super) struct Assignments {
    runs: HashMap<(String, i64), Bands>,
    tracks: Vec<Placement>,
}

#[derive(Debug)]
struct Placement {
    machine: String,
    physical: u32,
    limit: Option<u32>,
    rows: u32,
    intervals: Vec<(String, i64, i64, u32, Bands)>,
}

impl Assignments {
    pub(super) fn place(&mut self, tracks: &mut [Track<'_>]) {
        for track in &mut *tracks {
            track.runs.sort_unstable_by(|a, b| a.start.cmp(&b.start).then_with(|| a.key.cmp(&b.key)));
        }
        // A pan or zoom only changes clipping. Keep all reservations, even the off-screen ones.
        if tracks.len() == self.tracks.len()
            && tracks.iter().zip(&self.tracks).all(|(track, old)| {
                old.machine == track.lane.id
                    && old.physical == track.lane.rows
                    && old.limit == track.limit
                    && old.intervals.len() == track.runs.len()
                    && old.intervals.iter().zip(&track.runs).all(|((key, start, end, cores, _), run)| {
                        *key == run.key && *start == run.start && *end == run.until() && *cores == run.cores
                    })
            })
        {
            for (track, old) in tracks.iter_mut().zip(&self.tracks) {
                track.lane.rows = old.rows;
                for (run, (_, _, _, _, bands)) in track.runs.iter_mut().zip(&old.intervals) {
                    run.slots.clone_from(bands);
                }
            }
            return;
        }
        self.tracks.clear();
        let mut previous = std::mem::take(&mut self.runs);
        for track in tracks {
            let physical = track.lane.rows;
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
            self.tracks.push(Placement {
                machine: track.lane.id.clone(),
                physical,
                limit: track.limit,
                rows: track.lane.rows,
                intervals: track
                    .runs
                    .iter()
                    .map(|run| (run.key.clone(), run.start, run.until(), run.cores, run.slots.clone()))
                    .collect(),
            });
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

/// Collapse gaps only after clipping. Reservations and the slot numbers in tooltips stay physical.
pub(super) fn compact(lane: &mut Lane) {
    let mut used = vec![false; lane.rows as usize];
    for clip in lane.clips.iter().chain(&lane.progress).chain(&lane.next_up) {
        used[clip.top as usize..(clip.top + clip.rows) as usize].fill(true);
    }
    let mut positions = Vec::with_capacity(used.len());
    let mut numbers = Vec::new();
    for (slot, occupied) in used.into_iter().enumerate() {
        positions.push(numbers.len() as u32);
        if occupied {
            numbers.push(slot + 1);
        }
    }
    for clip in lane.clips.iter_mut().chain(&mut lane.progress).chain(&mut lane.next_up) {
        clip.top = positions[clip.top as usize];
    }
    lane.rows = numbers.len().max(1) as u32;
    if !numbers.is_empty() {
        let last = lane.rows - 1;
        lane.slots = (0..last)
            .step_by(4)
            .chain([last])
            .map(|row| SlotMark { row, text: numbers[row as usize].to_string() })
            .collect();
    }
}
