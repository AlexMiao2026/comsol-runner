//! Ended runs share one cursor for the chart and the command's grouped history.

use super::{Look, job_hue};
use crate::shared::Next;
use comsolq_shared::queue::{self, JobState, RunCounts, RunRecord, Timeline};
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct RunTimeline {
    pub title: String,
    pub tracks: Vec<RunTrack>,
    pub more: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct RunTrack {
    pub id: String,
    pub name: String,
    pub runs: Vec<RunCard>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct RunCard {
    pub key: String,
    pub title: String,
    pub time: String,
    pub detail: String,
    pub about: String,
    pub look: Look,
    pub hue: u8,
}

#[derive(Debug, Default)]
pub(super) struct Pages {
    /// Keep a copy of history only after the first page fills up.
    loaded: Option<Timeline>,
    pending: Option<u64>,
}

impl Pages {
    pub fn refresh(&mut self, state: &State) {
        self.merge(&state.timeline);
        let Some(loaded) = &mut self.loaded else { return };
        // Only the first page receives renames over the watch stream. Remember the last
        // name for older local runs too, even if the computer is later removed.
        for run in loaded.runs.iter_mut().skip(state.timeline.runs.len()) {
            if run.source.is_empty()
                && let Some(machine) = state.machine(&run.machine)
                && run.machine_name != machine.name
            {
                run.machine_name.clone_from(&machine.name);
            }
        }
    }

    fn merge(&mut self, recent: &Timeline) {
        let Some(loaded) = &mut self.loaded else { return };
        if recent.total == loaded.total && loaded.runs.starts_with(&recent.runs) {
            return;
        }
        // Keep all previously loaded runs behind the new first page, including a run pushed
        // off the watch stream while the next page is on its way.
        let first: HashSet<_> = recent.runs.iter().map(identity).collect();
        let overlap = loaded.runs.iter().take_while(|run| first.contains(&identity(run))).count();
        if recent.total.checked_sub(loaded.total) == Some((first.len() - overlap) as u64) {
            loaded.runs.splice(..overlap, recent.runs.iter().cloned());
            loaded.total = recent.total;
        } else {
            // A large gap, a clear or an import among older runs invalidates the old offsets.
            *self = Self::default();
        }
    }

    pub fn records<'a>(&'a self, state: &'a State) -> &'a [RunRecord] {
        &self.loaded.as_ref().unwrap_or(&state.timeline).runs
    }

    /// The watch sends 60 records. Fetch the next page once, leaving any more to the owner.
    pub fn preload(&mut self, state: &State) -> Next {
        if self.loaded.is_none() { self.older(state) } else { Next::Draw }
    }

    pub fn counts(&self, state: &State, project: Option<&str>) -> RunCounts {
        let saved = match project {
            Some(name) => state.project_counts.get(name).copied(),
            None => state.run_counts,
        };
        if let Some(counts) = saved {
            return counts;
        }
        // A standalone timeline or example may carry only the records themselves.
        let mut totals = RunCounts::default();
        let mut seen = HashSet::new();
        let jobs = state
            .jobs
            .iter()
            .filter(|job| project.is_none_or(|name| job.project == name))
            .map(|job| (("", job.id.as_str()), job.state));
        let history = self
            .records(state)
            .iter()
            .filter(|run| project.is_none_or(|name| run.project == name))
            .map(|run| (identity(run), run.state));
        for (key, status) in jobs.chain(history) {
            if !seen.insert(key) {
                continue;
            }
            match status {
                JobState::Done => totals.done += 1,
                JobState::Failed => totals.failed += 1,
                JobState::Stopped => totals.stopped += 1,
                _ => {}
            }
        }
        totals
    }

    pub fn older(&mut self, state: &State) -> Next {
        self.refresh(state);
        let recent = &state.timeline;
        let offset = self.loaded.as_ref().unwrap_or(recent).runs.len() as u64;
        if self.pending.is_some() || offset >= recent.total {
            return Next::Draw;
        }
        self.loaded.get_or_insert_with(|| recent.clone());
        self.pending = Some(offset);
        Next::Ask(queue::Request::Timeline { offset }.into())
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Queue(queue::Request::Timeline { offset }) = request else { return false };
        if self.pending != Some(*offset) {
            return true;
        }
        self.pending = None;
        let Answer::Report(report) = answer else { return false };
        let Ok(page) = Timeline::deserialize(&report.data) else { return false };
        if report.code != 0 {
            return false;
        }
        if let Some(loaded) = &mut self.loaded {
            // Either the watch or this reply can arrive first. Their pages can overlap.
            let known: HashSet<_> = loaded.runs.iter().map(identity).collect();
            let older: Vec<_> = page.runs.into_iter().filter(|run| !known.contains(&identity(run))).collect();
            if older.is_empty() {
                return false;
            }
            loaded.runs.extend(older);
        }
        true
    }

    pub fn more(&self, state: &State) -> String {
        let history = self.loaded.as_ref().unwrap_or(&state.timeline);
        if self.pending.is_none() && (history.runs.len() as u64) < history.total {
            "Show older runs".into()
        } else {
            String::new()
        }
    }

    pub fn view(&self, state: &State, project: Option<&str>) -> RunTimeline {
        let history = self.loaded.as_ref().unwrap_or(&state.timeline);
        let mut tracks = Vec::new();
        let mut positions = HashMap::new();
        for run in history.runs.iter().filter(|run| project.is_none_or(|name| run.project == name)) {
            let index = *positions.entry((&run.machine, &run.machine_name)).or_insert_with(|| {
                tracks.push(RunTrack {
                    id: key(&run.machine, &run.machine_name),
                    name: run.machine_name.clone(),
                    runs: vec![],
                });
                tracks.len() - 1
            });
            tracks[index].runs.push(card(run));
        }
        let loaded = tracks.iter().map(|track| track.runs.len() as u64).sum();
        let total = project.map_or(history.total, |name| state.project_counts.get(name).map_or(loaded, |c| c.total()));
        let more = if project.is_some() && loaded >= total && !state.project_counts.is_empty() {
            String::new()
        } else {
            self.more(state)
        };
        RunTimeline { title: format!("Run history · {}", words::grouped(total as i64)), tracks, more }
    }
}

fn identity(run: &RunRecord) -> (&str, &str) {
    (&run.source, &run.id)
}

fn key(first: &str, second: &str) -> String {
    format!("{}:{first}{second}", first.len())
}

pub(super) fn job_key(run: &RunRecord) -> String {
    key(&run.source, &run.id)
}

/// The owner may have opened a local record before its job details arrived.
pub(super) fn local_id(key: &str) -> Option<&str> {
    key.strip_prefix("0:")
}

fn card(run: &RunRecord) -> RunCard {
    let look = Look::from_state(run.state);
    let title = if run.source.is_empty() {
        format!("{} · {}", run.display_id(), run.name)
    } else {
        format!("{} · {} · {}", run.display_id(), run.source, run.name)
    };
    let end = words::stamp(run.end_ms as f64 / 1000.0);
    let (time, when) = match run.start_ms {
        Some(start) => {
            let elapsed = duration(run.end_ms.saturating_sub(start));
            let start = words::stamp(start as f64 / 1000.0);
            (format!("{end} · {elapsed}"), format!("Started {start}. Ended {end}. Duration {elapsed}."))
        }
        None => (format!("{end} · No start"), format!("Never started. Ended {end}.")),
    };
    let cores = run.cores.map(|n| format!(" · {}", words::plural(n, "core"))).unwrap_or_default();
    let solver = if run.replay { "Replay" } else { "COMSOL" };
    let detail = format!("{}{cores} · {solver}", look.word());
    let about = format!("{title} · {} · {}. {detail}. {when}", run.project, run.machine_name);
    RunCard { key: job_key(run), title, time, detail, about, look, hue: job_hue(&run.id) }
}

pub(super) fn duration(ms: i64) -> String {
    let seconds = ms / 1000;
    match ms {
        ..0 => "unknown".into(),
        0 => "under 1 ms".into(),
        1..1000 => format!("{ms} ms"),
        1000..60_000 => format!("{} s", ms as f64 / 1000.0),
        60_000..3_600_000 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min {} s", seconds / 3600, seconds / 60 % 60, seconds % 60),
    }
}
