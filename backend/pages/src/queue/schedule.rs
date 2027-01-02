//! One time scale for every computer. Only recorded starts take up slots.

mod axis;
mod memory;
mod meters;
mod scale;
mod slots;
#[cfg(test)]
mod tests;

use super::{Look, Memory, QueueControls, controls, job_hue, last_seen, list, timeline};
use crate::shared::{HelperControl, RamReading, ResourceUsage, System, Tone, closed_tone, ram, resources};
pub(super) use axis::Axis;
use comsolq_shared::queue::{Candidate, Job, Priority, RunRecord};
use comsolq_shared::{State, words};
pub use memory::RamBar;
pub use meters::{LaneMeter, MeterKind};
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
    pub live: bool,
    pub compress_idle: bool,
    pub clock: String,
    pub range: String,
    pub short_range: String,
    pub earlier: bool,
    pub later: bool,
    /// Default zoom position for commands without an explicit anchor.
    pub zoom_at: f64,
    pub can_zoom_in: bool,
    pub can_zoom_out: bool,
    pub detail: String,
    pub marks: Vec<Mark>,
    pub gaps: Vec<Gap>,
    pub lanes: Vec<Lane>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Gap {
    pub left: f64,
    pub width: f64,
    pub label: String,
    pub about: String,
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
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Lane {
    pub id: String,
    pub name: String,
    pub system: System,
    pub closed: String,
    pub closed_tone: Tone,
    /// Target for opening a registered computer from the queue host.
    pub settings: Option<String>,
    pub resources: ResourceUsage,
    pub ram: RamReading,
    pub ram_fill: f64,
    pub core_usage: String,
    pub meters: Vec<LaneMeter>,
    pub bars: Vec<RamBar>,
    /// Concurrent job rows, independent of the number of cores per job.
    pub rows: u32,
    /// Plot heights in pixels, excluding the RAM strip and separator.
    pub plot_height: u32,
    pub default_height: u32,
    pub min_height: u32,
    /// Actual history, followed by two independent columns without a time scale.
    pub clips: Vec<Clip>,
    pub progress: Vec<Clip>,
    pub next_up: Vec<Clip>,
}

/// One job in the visible time range or a side column. Left and width are fractions of its own column.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Clip {
    pub key: String,
    pub job: String,
    pub entry: String,
    /// Next up can edit this run even when its queue row contains several runs.
    pub menu: Option<QueueControls>,
    pub archive: bool,
    pub hue: u8,
    #[serde(rename = "priorityHue")]
    pub priority_hue: u8,
    pub look: Look,
    pub left: f64,
    pub width: f64,
    pub cores: String,
    pub top: u32,
    pub rows: u32,
    pub percent: u8,
    /// Names from long to short. The last is the job number, even for an imported run.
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
    offline: bool,
    matches: bool,
    slots: slots::Bands,
}

struct Track<'a> {
    lane: Lane,
    physical: u32,
    /// Current bookings and Next up use this limit. Recorded runs keep all their slots.
    booking_limit: Option<u32>,
    runs: Vec<Run<'a>>,
    next: Vec<(&'a Candidate, &'a Job)>,
}

pub(super) fn view(memory: &mut Memory, data: &list::Data, rows: &[list::Row]) -> Schedule {
    let state = data.state;
    let now = milliseconds(state.now);
    let mut axis = std::mem::take(&mut memory.axis);
    let mut tracks = tracks(memory, state, memory.plot_records(state), now);
    // Reserve every slot before filtering or cropping the picture.
    axis.slots.place(&mut tracks);
    let runs = tracks
        .iter()
        .flat_map(|t| &t.runs)
        .map(|r| (r.start, r.end))
        .chain(memory.chart.periods.iter().flatten().copied());
    let (window, mut schedule) = axis.layout(runs, now);
    let selected = memory.selected_id();
    // A list filter can hide a whole batch while its next run remains on the timeline.
    let filters = &memory.list_filters;
    let entries: HashSet<_> = if memory.hide_next || state.next_up.is_empty() {
        HashSet::new()
    } else if filters.look.is_none() && filters.project.is_none() && filters.find.is_empty() {
        rows.iter().map(|row| row.id.as_str()).collect()
    } else {
        list::waiting_entries(state).into_iter().map(|entry| entry.id).collect()
    };
    for Track { mut lane, runs, next, booking_limit, .. } in tracks {
        // Capacity is global even when the user filters the displayed jobs.
        if let Some(limit) = booking_limit
            && lane.resources.online
            && let Some(machine) = state.machine(&lane.id)
        {
            let booked: u64 = runs.iter().filter(|r| r.look == Look::Running).map(|r| u64::from(r.cores)).sum();
            lane.core_usage = format!("{booked} / {limit} cores");
            lane.meters = meters::readings(&lane, machine, state.now, booked);
        }
        // Hidden candidates still count towards the core limit.
        let mut remaining = booking_limit.unwrap_or(0);
        for (item, job) in next {
            if remaining == 0 {
                break;
            }
            remaining = remaining.saturating_sub(item.cores);
            // A held retry can have its own row alongside a group from the same batch.
            let entry = entries.get(job.id.as_str()).or_else(|| entries.get(job.submission()));
            if let Some(entry) = entry
                && memory.timeline_filters.matches_job(state, job)
            {
                let clip =
                    candidate(data, item, job, entry, &lane.name, lane.next_up.len() as u32, selected == Some(&job.id));
                if clip.picked {
                    schedule.detail.clone_from(&clip.about);
                }
                lane.next_up.push(clip);
            }
        }
        if memory.show_ram {
            lane.bars = memory::bars(window, state.memory_history.get(&lane.id).map_or(&[], Vec::as_slice));
        }
        // Runs are sorted by start time. Reuse a row at an exact handoff, even if the
        // physical reservation was split. The tooltip retains the complete slot list.
        let mut ends = Vec::new();
        for run in runs {
            if !run.matches {
                continue;
            }
            let progress = run.look == Look::Running && !run.offline;
            let picked = selected == Some(&run.key);
            let geometry = window.clip(run.start, run.end);
            if geometry.is_none() && !progress && !picked {
                continue;
            }
            let mut clip = run.clip(&lane.name, picked);
            if picked {
                schedule.detail.clone_from(&clip.about);
            }
            if geometry.is_none() && !progress {
                continue;
            }
            let row = ends.iter().position(|&end| end <= run.start).unwrap_or(ends.len());
            if row == ends.len() {
                ends.push(run.until());
            } else {
                ends[row] = run.until();
            }
            clip.top = row as u32;
            if progress {
                lane.progress.push(Clip {
                    key: format!("{}/progress", run.key),
                    about: format!("{} · {}%", clip.about, clip.percent),
                    ..clip.clone()
                });
            }
            if let Some((left, width)) = geometry {
                lane.clips.push(Clip { key: format!("{}/0", run.key), left, width, ..clip });
            }
        }
        lane.rows = ends.len().max(lane.next_up.len()).max(1) as u32;
        memory.lane_heights.apply(&mut lane);
        schedule.lanes.push(lane);
    }
    memory.axis = axis;
    schedule
}

fn candidate(
    data: &list::Data,
    item: &Candidate,
    job: &Job,
    entry: &str,
    machine: &str,
    row: u32,
    picked: bool,
) -> Clip {
    let priority = list::priority(job.priority);
    let cores = words::plural(item.cores, "core");
    let gpu = if item.gpu { " · GPU" } else { "" };
    Clip {
        key: format!("{}/next", job.id),
        job: job.id.clone(),
        entry: entry.into(),
        menu: Some(controls::view(data, &[job], Some(&job.id), controls::Location::Row)),
        archive: false,
        hue: job_hue(&job.id),
        priority_hue: list::priority_hue(Some(job.priority)),
        look: Look::Waiting,
        left: 0.0,
        width: 1.0,
        cores: cores.clone(),
        top: row,
        rows: 1,
        percent: 0,
        names: names(job),
        more: vec![format!("{priority} · {cores}"), priority.into()],
        warned: !job.warning.is_empty(),
        picked,
        about: format!(
            "Next up · {} · {} · {priority} · {machine} · {cores} · {} GB{gpu}",
            job.display_id(),
            job.name,
            item.memory
        ),
    }
}

fn milliseconds(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn tracks<'a>(
    memory: &'a Memory,
    state: &'a State,
    records: impl Iterator<Item = &'a RunRecord>,
    now: i64,
) -> Vec<Track<'a>> {
    let mut tracks = Vec::new();
    let mut indices = HashMap::new();
    for machine in &state.machines {
        indices.insert((machine.id.as_str(), machine.name.as_str()), tracks.len());
        tracks.push(Track {
            physical: machine.cores,
            booking_limit: Some(machine.core_limit),
            lane: Lane {
                id: machine.id.clone(),
                name: machine.name.clone(),
                system: System::of(&machine.system),
                closed: machine.closed(state.now),
                closed_tone: closed_tone(machine),
                settings: HelperControl::can_open_settings(state).then(|| machine.id.clone()),
                resources: resources(state, machine),
                ram: ram(state, &machine.id),
                ram_fill: machine.live_ram(state.now).map_or(0., |sample| sample.fraction()),
                core_usage: String::new(),
                meters: vec![],
                bars: vec![],
                rows: 0,
                plot_height: 0,
                default_height: 0,
                min_height: 0,
                clips: vec![],
                progress: vec![],
                next_up: vec![],
            },
            runs: vec![],
            next: vec![],
        });
    }
    let local: HashMap<_, _> = memory.jobs(state).map(|j| (j.id.as_str(), j)).collect();
    for item in &state.next_up {
        if !memory.hide_next
            && let Some(job) = local.get(item.id.as_str())
            && job.is_waiting()
            && let Some(machine) = state.machine(&item.machine)
        {
            let index = indices[&(machine.id.as_str(), machine.name.as_str())];
            tracks[index].next.push((item, job));
        }
    }
    let mut add = |id: &'a str, name: &'a str, run: Run<'a>| {
        let index = *indices.entry((id, name)).or_insert_with(|| {
            let index = tracks.len();
            tracks.push(Track {
                physical: 0,
                booking_limit: None,
                lane: Lane {
                    id: format!("{}:{id}{name}", id.len()),
                    name: name.into(),
                    system: System::of(run.record.and_then(|r| r.system.as_deref()).unwrap_or(name)),
                    closed: String::new(),
                    closed_tone: Tone::Plain,
                    settings: None,
                    resources: ResourceUsage::default(),
                    ram: RamReading::new("RAM".into(), None),
                    ram_fill: 0.,
                    core_usage: String::new(),
                    meters: vec![],
                    bars: vec![],
                    rows: 0,
                    plot_height: 0,
                    default_height: 0,
                    min_height: 0,
                    clips: vec![],
                    progress: vec![],
                    next_up: vec![],
                },
                runs: vec![],
                next: vec![],
            });
            index
        });
        let track = &mut tracks[index];
        if let Some(cores) = run.record.and_then(|r| r.machine_cores) {
            track.physical = track.physical.max(cores);
        }
        track.runs.push(run);
    };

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
                offline: false,
                matches: job.is_some_and(|j| memory.timeline_filters.matches_job(state, j))
                    || memory.timeline_filters.matches_record(record),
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
        let seen = last_seen(state, job);
        let end = if job.is_active() {
            seen.map_or(now, milliseconds)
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
                offline: seen.is_some(),
                matches: memory.timeline_filters.matches_job(state, job),
                slots: vec![],
            },
        );
    }
    tracks
}

impl Run<'_> {
    fn priority_value(&self) -> Option<Priority> {
        self.record.and_then(|r| r.priority).or_else(|| self.job.map(|j| j.priority))
    }

    fn priority(&self) -> &'static str {
        self.priority_value().map_or("Unknown", list::priority)
    }

    fn about(&self, machine: &str) -> String {
        let (id, name, project) = self.labels();
        let source = self.record.map_or_else(
            || self.job.map_or_else(String::new, |job| super::runtime(job.is_python()).into()),
            |r| {
                let runtime = super::recorded_runtime(r);
                if r.source.is_empty() { runtime.into() } else { format!("{} · {runtime}", r.source) }
            },
        );
        let when = axis::range(self.start, self.end, true);
        let duration = timeline::duration(self.end - self.start);
        let cores = words::plural(self.cores, "core");
        let slots = slots::label(&self.slots);
        let mut parts = vec![
            format!("{id} · {name}"),
            project.into(),
            source,
            self.priority().into(),
            if self.offline {
                format!("Last seen on {machine} · {}%", self.job.map_or(0, |job| job.percent))
            } else {
                format!("{} on {machine}", self.look.word())
            },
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
            return (record.display_id(), &record.name, &record.project);
        }
        let job = self.job.expect("a run without a history record has a job");
        (job.display_id(), &job.name, &job.project)
    }

    fn clip(&self, machine: &str, picked: bool) -> Clip {
        let (id, name, _) = self.labels();
        let cores = words::plural(self.cores, "core");
        let percent = self.job.map_or(if self.look == Look::Done { 100 } else { 0 }, |j| j.percent);
        let priority = self.priority();
        let status = if self.offline {
            format!("Last seen · {percent}%")
        } else if self.look == Look::Running {
            let seconds = (self.end - self.start) / 1000;
            let elapsed = if seconds < 60 { format!("{seconds} s") } else { words::span(seconds as f64) };
            format!("{elapsed} elapsed")
        } else {
            self.look.word().into()
        };
        let more = vec![format!("{status} · {priority} · {cores}"), format!("{status} · {priority}"), status];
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
            menu: None,
            archive: self.job.is_none(),
            hue: job_hue(self.record.map_or(&self.key, |r| &r.id)),
            priority_hue: list::priority_hue(self.priority_value()),
            look: self.look,
            left: 0.0,
            width: 1.0,
            cores,
            top: 0,
            rows: 1,
            percent,
            names,
            more,
            warned: self.job.is_some_and(|j| !j.warning.is_empty()),
            picked,
            about: self.about(machine),
        }
    }
}

/// Names from long to short. A run of a batch is named by what is different in it.
fn names(job: &Job) -> Vec<String> {
    let id = job.display_id();
    if job.batch.is_none() || job.own.is_empty() {
        let words: Vec<&str> = job.name.split(' ').collect();
        let shorter = (1..words.len()).rev().map(|n| format!("{}…", words[..n].join(" ").trim_end_matches(',')));
        let first = job.name.split(',').next().unwrap_or_default().to_owned();
        return [format!("{id} · {}", job.name), job.name.clone(), first]
            .into_iter()
            .chain(shorter)
            .chain([id.into()])
            .collect();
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
    let full = full.join(", ");
    vec![format!("{id} · {full}"), full, format!("{id} · {}", short.join(", ")), id.into()]
}

/// `07` of `layout_07`, or the whole name if it does not end with a number.
fn last_number(name: &str) -> &str {
    let number = &name[name.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
    if number.is_empty() { name } else { number }
}
