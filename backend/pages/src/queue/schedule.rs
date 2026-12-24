//! One time scale for every computer. Only recorded starts take up slots.

mod axis;
mod slots;
#[cfg(test)]
mod tests;

use super::{Look, Memory, job_hue, list, timeline};
use crate::shared::System;
pub(super) use axis::Axis;
use comsolq_shared::queue::{Job, RunRecord};
use comsolq_shared::{State, words};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Places on the time axis are parts of its width, from 0 to 1.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Schedule {
    pub now: f64,
    pub show_now: bool,
    pub clock: String,
    pub range: String,
    pub earlier: bool,
    pub later: bool,
    /// Anchor for zoom buttons. The wheel uses the pointer instead.
    pub zoom_at: f64,
    pub can_zoom_in: bool,
    pub can_zoom_out: bool,
    pub detail: String,
    pub marks: Vec<Mark>,
    pub lanes: Vec<Lane>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Mark {
    pub at: f64,
    /// Empty where it would stand too close to the clock or to an end.
    pub text: String,
    pub gone: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Lane {
    pub id: String,
    pub name: String,
    pub system: System,
    pub closed: String,
    pub usage: String,
    /// One row per logical slot. A later change to the limit cannot hide a run.
    pub rows: u32,
    pub slots: Vec<SlotMark>,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SlotMark {
    /// Zero-based row. The text counts from one.
    pub row: u32,
    pub text: String,
}

/// A contiguous part of one run. All its parts have the same job key.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Clip {
    pub key: String,
    pub job: String,
    pub entry: String,
    pub archive: bool,
    pub hue: u8,
    pub look: Look,
    pub left: f64,
    pub width: f64,
    pub top: u32,
    pub rows: u32,
    pub percent: u8,
    /// Names from long to short. The first one with enough room is shown, one line for each part.
    pub names: Vec<String>,
    pub more: Vec<String>,
    pub warned: bool,
    pub picked: bool,
    pub about: String,
}

struct Run<'a> {
    job: Option<&'a Job>,
    record: Option<&'a RunRecord>,
    key: String,
    start: i64,
    end: i64,
    cores: u32,
    look: Look,
    matches: bool,
    slots: slots::Bands,
}

struct Track<'a> {
    lane: Lane,
    runs: Vec<Run<'a>>,
}

pub(super) fn view(memory: &mut Memory, state: &State) -> Schedule {
    let now = milliseconds(state.now);
    let mut axis = std::mem::take(&mut memory.axis);
    let mut tracks = tracks(memory, state, memory.timeline.records(state), now);
    // Reserve every slot before filtering or cropping the picture.
    axis.slots.place(&mut tracks);
    let runs = tracks.iter().flat_map(|t| &t.runs);
    let (window, mut schedule) = axis.layout(runs, now);
    let selected = memory.selected_id();
    for Track { mut lane, runs } in tracks {
        if lane.rows == 0 {
            continue;
        }
        let busy = runs.iter().filter(|r| r.look == Look::Running).map(|r| r.cores).sum::<u32>();
        lane.usage = format!("{busy} / {} slots in use", lane.rows);
        lane.slots = slots::marks(lane.rows);
        for run in runs.into_iter().filter(|r| r.matches) {
            let picked = selected == Some(&run.key);
            let Some((left, width)) = window.clip(run.start, run.end) else {
                if picked {
                    schedule.detail = run.about(&lane.name);
                }
                continue;
            };
            let clip = run.clip(&lane.name, left, width);
            if picked {
                schedule.detail.clone_from(&clip.about);
            }
            for (piece, band) in run.slots.iter().enumerate() {
                lane.clips.push(Clip {
                    key: format!("{}/{piece}", run.key),
                    top: band.start,
                    rows: band.end - band.start,
                    picked,
                    ..clip.clone()
                });
            }
        }
        schedule.lanes.push(lane);
    }
    memory.axis = axis;
    schedule
}

fn milliseconds(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn tracks<'a>(memory: &'a Memory, state: &'a State, records: &'a [RunRecord], now: i64) -> Vec<Track<'a>> {
    let mut tracks = Vec::new();
    let mut indices = HashMap::new();
    for machine in &state.machines {
        indices.insert((machine.id.as_str(), machine.name.as_str()), tracks.len());
        tracks.push(Track {
            lane: Lane {
                id: machine.id.clone(),
                name: machine.name.clone(),
                system: System::of(&machine.system),
                closed: machine.closed(state.now),
                usage: String::new(),
                rows: machine.cores,
                slots: vec![],
                clips: vec![],
            },
            runs: vec![],
        });
    }
    let mut add = |id: &'a str, name: &'a str, run: Run<'a>| {
        let index = *indices.entry((id, name)).or_insert_with(|| {
            let index = tracks.len();
            tracks.push(Track {
                lane: Lane {
                    id: format!("{}:{id}{name}", id.len()),
                    name: name.into(),
                    system: System::of(run.record.and_then(|r| r.system.as_deref()).unwrap_or(name)),
                    closed: String::new(),
                    usage: String::new(),
                    rows: 0,
                    slots: vec![],
                    clips: vec![],
                },
                runs: vec![],
            });
            index
        });
        let track = &mut tracks[index];
        if let Some(cores) = run.record.and_then(|r| r.machine_cores) {
            track.lane.rows = track.lane.rows.max(cores);
        }
        track.runs.push(run);
    };

    let local: HashMap<_, _> = memory.jobs(state).map(|j| (j.id.as_str(), j)).collect();
    let mut seen = HashSet::new();
    for record in records {
        if !seen.insert((&*record.source, &*record.id)) {
            continue;
        }
        let Some(start) = record.start_ms else { continue };
        let Some(cores) = record.cores else { continue };
        let job = local.get(record.id.as_str()).copied().filter(|_| record.source.is_empty());
        let name = state
            .machine(&record.machine)
            .filter(|_| record.source.is_empty())
            .map_or(&*record.machine_name, |m| &m.name);
        add(
            &record.machine,
            name,
            Run {
                job,
                record: Some(record),
                key: job.map_or_else(|| timeline::job_key(record), |j| j.id.clone()),
                start,
                end: record.end_ms,
                cores,
                look: Look::from_state(record.state),
                matches: job.is_some_and(|j| memory.matches_job(j)) || memory.matches_record(record),
                slots: vec![],
            },
        );
    }
    for job in memory.jobs(state) {
        if job.is_waiting() || seen.contains(&("", &*job.id)) {
            continue;
        }
        let (Some(machine), Some(start), Some(cores)) = (&job.machine, job.start, job.cores) else { continue };
        let start = milliseconds(start);
        let end = if job.is_active() {
            now
        } else if let Some(end) = job.ended_at.or(job.end) {
            milliseconds(end)
        } else {
            continue;
        };
        if start > end {
            continue;
        }
        let name = state.machine(machine).map_or(&**machine, |m| &m.name);
        add(
            machine,
            name,
            Run {
                job: Some(job),
                record: None,
                key: job.id.clone(),
                start,
                end,
                cores,
                look: Look::of(job),
                matches: memory.matches_job(job),
                slots: vec![],
            },
        );
    }
    tracks
}

impl Run<'_> {
    fn priority(&self) -> &'static str {
        self.record.and_then(|r| r.priority).or_else(|| self.job.map(|j| j.priority)).map_or("Unknown", list::priority)
    }

    fn about(&self, machine: &str) -> String {
        let (id, name, project) = self.labels();
        let source = self.record.map_or_else(String::new, |r| {
            let solver = if r.replay { "Replay" } else { "COMSOL" };
            if r.source.is_empty() { solver.into() } else { format!("{} · {solver}", r.source) }
        });
        let when = axis::range(self.start, self.end, true);
        let duration = timeline::duration(self.end - self.start);
        let cores = words::plural(self.cores, "core");
        let slots = slots::label(&self.slots);
        let mut parts = vec![
            format!("{id} · {name}"),
            project.into(),
            source,
            self.priority().into(),
            format!("{} on {machine}", self.look.word()),
            format!("{cores} · {slots}"),
            format!("{when} · {duration}"),
        ];
        if let Some(job) = self.job {
            parts.push(words::listed(job.params.iter().map(|(k, v)| format!("{k} {v}"))));
            if let Some(gb) = job.memory {
                parts.push(format!("{gb} GB"));
            }
            if job.gpu {
                parts.push("GPU".into());
            }
            parts.extend([job.error.clone(), job.warning.clone()]);
        }
        parts.retain(|s| !s.is_empty());
        parts.join(" · ")
    }

    fn labels(&self) -> (&str, &str, &str) {
        if let Some(record) = self.record {
            return (&record.id, &record.name, &record.project);
        }
        let job = self.job.expect("a run without a history record has a job");
        (&job.id, &job.name, &job.project)
    }

    fn clip(&self, machine: &str, left: f64, width: f64) -> Clip {
        let (id, name, _) = self.labels();
        let cores = words::plural(self.cores, "core");
        let percent = self.job.map_or(if self.look == Look::Done { 100 } else { 0 }, |j| j.percent);
        let priority = self.priority();
        let status = if self.look == Look::Running { format!("{percent}%") } else { self.look.word().into() };
        let more = if self.look == Look::Running
            && self.job.is_some_and(|job| job.priority == comsolq_shared::queue::Priority::Cutoff)
        {
            vec![format!("{cores} · {status}"), status]
        } else {
            vec![format!("{priority} · {cores} · {status}"), format!("{priority} · {status}"), status]
        };
        let names = self.job.map_or_else(
            || {
                let source = self.record.map_or("", |r| &r.source);
                let label = if source.is_empty() { id.to_owned() } else { format!("{id} · {source}") };
                vec![format!("{label} · {name}"), label, id.into()]
            },
            names,
        );
        Clip {
            key: String::new(),
            job: self.key.clone(),
            entry: self.key.clone(),
            archive: self.job.is_none(),
            hue: job_hue(id),
            look: self.look,
            left,
            width,
            top: 0,
            rows: 0,
            percent,
            names,
            more,
            warned: self.job.is_some_and(|j| !j.warning.is_empty()),
            picked: false,
            about: self.about(machine),
        }
    }
}

/// Names from long to short. A run of a batch is named by what is different in it.
pub(super) fn names(job: &Job) -> Vec<String> {
    if job.is_active() && job.priority == comsolq_shared::queue::Priority::Cutoff {
        return vec![format!("{} · Cutoff · {}", job.id, job.name), format!("{} · Cutoff", job.id), job.id.clone()];
    }
    if job.batch.is_none() {
        let words: Vec<&str> = job.name.split(' ').collect();
        let shorter = (1..words.len()).rev().map(|n| format!("{}…", words[..n].join(" ").trim_end_matches(',')));
        let first = job.name.split(',').next().unwrap_or_default().to_owned();
        return [job.name.clone(), first].into_iter().chain(shorter).chain([job.id.clone()]).collect();
    }
    let own: Vec<(&str, &str)> =
        job.own.iter().map(|(name, value)| (name.as_str(), value.trim_end_matches(".mph"))).collect();
    let full: Vec<String> = own
        .iter()
        .map(|(name, value)| if *name == "file" { (*value).into() } else { format!("{name} {value}") })
        .collect();
    let short: Vec<&str> = own
        .iter()
        .map(
            |(name, value)| if *name == "file" { last_number(value) } else { value.split(' ').next().unwrap_or(value) },
        )
        .collect();
    vec![full.join(", "), format!("{} · {}", job.id, short.join(", ")), job.id.clone()]
}

/// `07` of `layout_07`, or the whole name if it does not end with a number.
fn last_number(name: &str) -> &str {
    let number = &name[name.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
    if number.is_empty() { name } else { number }
}
