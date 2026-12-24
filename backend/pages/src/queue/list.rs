//! Group waiting jobs into rows for the window and whole submissions for the command.

use super::controls::{self, Location, QueueControls};
use super::{Detail, Look, Memory, detail, fits, job_hue, machine_name};
use crate::shared::{Remark, Tone, matches};
use comsolq_shared::queue::{Job, JobState, Priority};
use comsolq_shared::{State, words};
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::HashMap;

/// Ended jobs that are shown at first.
const ENDED_FIRST: usize = 6;
/// With more runs than this the strip puts them together by state.
const STRIP: usize = 60;

pub(super) struct List {
    pub rows: Vec<Row>,
    pub more: String,
    pub nothing: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Row {
    /// The number of the job or batch.
    pub id: String,
    pub name: String,
    /// Its number, project and agent.
    pub about: String,
    pub hue: u8,
    pub look: Look,
    /// Its place in the queue, while it waits.
    pub place: Option<u32>,
    /// None once all runs have ended.
    pub ticked: Option<bool>,
    pub movable: bool,
    /// A history record with no corresponding local job.
    pub archive: bool,
    /// Tooltip for the Resume shortcut. Empty hides it.
    pub resume: String,
    pub controls: QueueControls,
    /// Empty when the runs of a batch have different files.
    pub file: String,
    pub params: Vec<Param>,
    pub machine: String,
    pub cores: String,
    pub memory: String,
    pub gpu: bool,
    pub priority: String,
    pub priority_hue: u8,
    pub progress: Progress,
    /// Only of the open one.
    pub detail: Option<Detail>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Param {
    pub name: String,
    pub value: String,
    /// The runs of the batch have different ones.
    pub varies: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Progress {
    /// One part for a job, one for each run of a batch.
    pub parts: Vec<Part>,
    /// `63%`, or empty.
    pub percent: String,
    pub text: String,
    pub more: String,
    pub remark: Option<Remark>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Part {
    pub look: Look,
    pub runs: u32,
    pub percent: u8,
}

/// Everything that was handed in with one command.
pub(super) struct Entry<'a> {
    pub id: &'a str,
    pub jobs: Vec<&'a Job>,
    pub active: Vec<&'a Job>,
    /// In the order of the queue.
    pub waiting: Vec<&'a Job>,
}

impl<'a> Entry<'a> {
    pub fn single(job: &'a Job) -> Self {
        Self {
            id: &job.id,
            jobs: vec![job],
            active: job.is_active().then_some(job).into_iter().collect(),
            waiting: job.is_waiting().then_some(job).into_iter().collect(),
        }
    }

    fn all(jobs: impl Iterator<Item = &'a Job>) -> Vec<Self> {
        let mut entries: Vec<Self> = Vec::new();
        let mut indices = HashMap::new();
        for job in jobs {
            let index = *indices.entry(job.submission()).or_insert_with(|| {
                entries.push(Self { id: job.submission(), jobs: vec![], active: vec![], waiting: vec![] });
                entries.len() - 1
            });
            entries[index].jobs.push(job);
        }
        for entry in &mut entries {
            entry.active = entry.jobs.iter().copied().filter(|j| j.is_active()).collect();
            entry.waiting = entry.jobs.iter().copied().filter(|j| j.is_waiting()).collect();
            entry.waiting.sort_by(|a, b| queue_order(a, b));
        }
        entries
    }

    pub fn is_batch(&self) -> bool {
        self.jobs[0].batch.as_deref() == Some(self.id)
    }

    fn is_open(&self) -> bool {
        !self.active.is_empty() || !self.waiting.is_empty()
    }

    fn ended_at(&self) -> f64 {
        self.jobs.iter().filter_map(|j| j.ended_at).fold(0.0, f64::max)
    }

    fn look(&self) -> Look {
        if !self.active.is_empty() {
            Look::Running
        } else if !self.waiting.is_empty() {
            if self.waiting.iter().all(|j| j.paused) { Look::Paused } else { Look::Waiting }
        } else {
            [Look::Failed, Look::Stopped]
                .into_iter()
                .find(|look| self.jobs.iter().any(|j| Look::of(j) == *look))
                .unwrap_or(Look::Done)
        }
    }
}

pub(super) fn matches_jobs(memory: &Memory, jobs: &[&Job]) -> bool {
    let job = jobs[0];
    if memory.project.as_ref().is_some_and(|project| job.project != *project) {
        return false;
    }
    if memory.look.is_some_and(|look| !jobs.iter().any(|j| fits(look, j))) {
        return false;
    }
    if memory.find.is_empty() {
        return true;
    }
    let mut text = [job.submission(), &job.name, &job.project, &job.agent].join(" ");
    for job in jobs {
        text.extend([" ", &job.id, " ", &job.file]);
        text.extend(job.params.iter().flat_map(|(name, value)| [" ", name, " ", value]));
    }
    matches(&memory.find, &text)
}

fn queue_order(a: &Job, b: &Job) -> Ordering {
    a.priority.cmp(&b.priority).then(a.order.cmp(&b.order))
}

pub(super) fn waiting_entries(state: &State) -> Vec<Entry<'_>> {
    let (held, waiting): (Vec<_>, Vec<_>) =
        state.jobs.iter().filter(|j| j.is_waiting()).partition(|j| j.restart_after.is_some());
    let mut rows: Vec<_> = held.into_iter().map(Entry::single).collect();
    for group in Entry::all(waiting.into_iter()) {
        let first = group.jobs[0];
        if group.jobs.len() == 1
            || group.jobs.iter().any(|job| job.priority != first.priority || job.set.machine != first.set.machine)
        {
            rows.extend(group.jobs.into_iter().map(Entry::single));
        } else {
            rows.push(group);
        }
    }
    rows
}

pub(super) fn open<'a>(memory: &Memory, state: &'a State) -> Vec<Entry<'a>> {
    let mut open: Vec<_> = waiting_entries(state).into_iter().filter(|e| matches_jobs(memory, &e.jobs)).collect();
    sort_open(&mut open);
    open
}

fn sort_open(open: &mut [Entry]) {
    open.sort_by(|a, b| match (a.active.first(), b.active.first()) {
        (Some(a), Some(b)) => a.start.unwrap_or(0.0).total_cmp(&b.start.unwrap_or(0.0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => queue_order(a.waiting[0], b.waiting[0]),
    });
}

pub(super) fn waiting(memory: &Memory, state: &State) -> List {
    let rows: Vec<_> = open(memory, state)
        .iter()
        .enumerate()
        .map(|(index, entry)| row(memory, state, entry, Some(index as u32 + 1)))
        .collect();
    let nothing = if !rows.is_empty() {
        ""
    } else if state.jobs.iter().any(|job| job.is_waiting()) {
        "No waiting jobs match."
    } else {
        "No jobs waiting."
    };
    List { rows, more: String::new(), nothing: nothing.into() }
}

pub(super) fn selected(memory: &Memory, state: &State) -> Option<Row> {
    let id = memory.selected_id()?;
    let job = state.jobs.iter().find(|job| job.id == id && job.is_active() && memory.matches_job(job))?;
    Some(row(memory, state, &Entry::single(job), None))
}

/// What runs comes first, then what waits in the order of the queue, then what has ended, newest first.
pub(super) fn all(memory: &Memory, state: &State) -> List {
    let (mut open, mut ended): (Vec<_>, Vec<_>) =
        Entry::all(state.jobs.iter()).into_iter().filter(|e| matches_jobs(memory, &e.jobs)).partition(Entry::is_open);
    sort_open(&mut open);
    // History has already been filtered by the engine, including matches across runs of one batch.
    ended.extend(Entry::all(memory.reports.older(state)));
    ended.sort_by(|a, b| b.ended_at().total_cmp(&a.ended_at()));

    let nothing = match () {
        () if !open.is_empty() || !ended.is_empty() => "",
        () if state.jobs.is_empty() => "Nothing to run yet.",
        () => "Nothing matches.",
    };
    let found = ended.len();
    if !memory.all_ended && memory.look.is_none() && memory.find.is_empty() {
        let mut n = 0;
        ended.retain(|e| {
            n += 1;
            n <= ENDED_FIRST || memory.open.as_deref() == Some(e.id)
        });
    }
    let more = if found > ended.len() {
        format!("Show {} more that ended", found - ended.len())
    } else {
        memory.reports.more(state)
    };
    let mut place = 0;
    let rows = open
        .iter()
        .chain(&ended)
        .map(|entry| {
            let waits = entry.active.is_empty() && !entry.waiting.is_empty();
            place += u32::from(waits);
            row(memory, state, entry, waits.then_some(place))
        })
        .collect();
    List { rows, more, nothing: nothing.into() }
}

pub(super) fn row(memory: &Memory, state: &State, entry: &Entry, place: Option<u32>) -> Row {
    let first = entry.jobs[0];
    let batch = state.batches.iter().find(|b| b.id == entry.id);
    let shown =
        [&entry.waiting, &entry.active, &entry.jobs].into_iter().find(|jobs| !jobs.is_empty()).unwrap_or(&entry.jobs);
    let each = if entry.jobs.len() > 1 { " each" } else { "" };
    let mut machines: Vec<String> = Vec::new();
    for name in shown.iter().map(|j| target(state, j)) {
        if !machines.contains(&name) {
            machines.push(name);
        }
    }
    let (file, params) = params(entry);
    Row {
        id: entry.id.into(),
        name: batch.map_or(&first.name, |b| &b.name).clone(),
        about: [entry.id, &first.project, &first.agent].join(" · "),
        hue: job_hue(entry.id),
        look: entry.look(),
        place,
        ticked: (!entry.waiting.is_empty()).then(|| memory.ticked.contains(entry.id)),
        movable: place.is_some(),
        archive: false,
        resume: if entry.look() != Look::Paused {
            String::new()
        } else if first.priority == Priority::Cutoff {
            let host =
                first.set.machine.as_ref().map_or_else(|| "one eligible computer".into(), |id| machine_name(state, id));
            format!("May interrupt lower-priority jobs on {host}")
        } else {
            "Allow this job to start".into()
        },
        controls: controls::view(state, &entry.jobs, Some(entry.id), Location::Row),
        file,
        params,
        machine: machines.join(", "),
        cores: shown[0].cores.map_or(String::new(), |n| words::plural(n, "core") + each),
        memory: shown[0].memory.map_or(String::new(), |n| format!("{n} GB{each}")),
        gpu: shown.iter().any(|j| j.gpu),
        priority: priority(shown[0].priority).into(),
        priority_hue: priority_hue(Some(shown[0].priority)),
        progress: if entry.is_batch() { progress_of_batch(state, entry) } else { progress_of_job(state, first) },
        detail: (memory.selected_id() == Some(entry.id)
            || (memory.open.as_deref() == Some(entry.id)
                && entry.jobs.iter().any(|job| Some(&job.id) == memory.run.as_ref())))
        .then(|| detail::view(memory, state, entry)),
    }
}

pub(super) fn target(state: &State, job: &Job) -> String {
    let (id, fallback) =
        if job.is_waiting() { (&job.set.machine, "Any computer") } else { (&job.machine, "Unassigned") };
    id.as_ref().map_or_else(|| fallback.into(), |id| machine_name(state, id))
}

pub(super) fn priority(priority: Priority) -> &'static str {
    match priority {
        Priority::Cutoff => "Cutoff",
        Priority::High => "High",
        Priority::Medium => "Medium",
        Priority::Low => "Low",
    }
}

pub(super) fn priority_hue(priority: Option<Priority>) -> u8 {
    match priority {
        Some(Priority::Cutoff) => 3,
        Some(Priority::High) => 2,
        Some(Priority::Medium) => 0,
        Some(Priority::Low) | None => 5,
    }
}

/// The file and the parameters. In a batch the ones that differ come first, from the first to the last value.
fn params(entry: &Entry) -> (String, Vec<Param>) {
    let first = entry.jobs[0];
    let param = |(name, value): &(String, String)| Param { name: name.clone(), value: value.clone(), varies: false };
    if !entry.is_batch() {
        return (first.file.clone(), first.params.iter().map(param).collect());
    }
    let own = first.own.iter().enumerate().map(|(i, (name, _))| {
        let values: Vec<&str> =
            entry.jobs.iter().filter_map(|j| j.own.get(i)).map(|(_, value)| value.as_str()).collect();
        let files = name == "file";
        Param {
            name: if files { String::new() } else { name.clone() },
            value: range(&values, if files { "file" } else { "value" }),
            varies: true,
        }
    });
    let shared = first.params.iter().filter(|(name, _)| !first.own.iter().any(|(own, _)| own == name)).map(param);
    let file = if first.own.iter().any(|(name, _)| name == "file") { String::new() } else { first.file.clone() };
    (file, own.chain(shared).collect())
}

/// `0.4, 0.6, 0.8 mm` or `0.40 … 1.55 mm · 24 values` for one parameter in several runs.
fn range(values: &[&str], word: &str) -> String {
    let mut all: Vec<&str> = Vec::new();
    for value in values {
        if !all.contains(value) {
            all.push(value);
        }
    }
    let last = all.len() - 1;
    let unit = all[0].find(' ').map_or("", |at| &all[0][at..]);
    let short: Vec<&str> =
        all.iter()
            .enumerate()
            .map(|(i, value)| {
                if i < last && all.iter().all(|v| v.ends_with(unit)) {
                    &value[..value.len() - unit.len()]
                } else {
                    value
                }
            })
            .collect();
    if all.len() < 4 {
        short.join(", ")
    } else {
        format!("{} … {} · {}", short[0], short[last], words::plural(all.len() as i64, word))
    }
}

fn progress_of_job(state: &State, job: &Job) -> Progress {
    let (text, more) = time(state, job);
    Progress {
        parts: vec![Part { look: Look::of(job), runs: 1, percent: job.percent }],
        percent: if job.is_active() { format!("{}%", job.percent) } else { String::new() },
        text,
        more,
        remark: remark(job),
    }
}

/// Elapsed time and recorded outcomes.
fn time(state: &State, job: &Job) -> (String, String) {
    let ended = |word: &str| {
        let at = job.ended_at.unwrap_or(state.now);
        (
            format!("{word} {}", words::moment(at, state.now)),
            job.start.map_or("did not start".into(), |start| format!("took {}", words::span(at - start))),
        )
    };
    match job.state {
        JobState::Stopping => ("Stopping".into(), String::new()),
        JobState::Running => (
            job.start.map_or("Running".into(), |start| format!("Running for {}", words::span(state.now - start))),
            String::new(),
        ),
        JobState::Waiting => {
            let text = if job.paused {
                "Paused"
            } else if job.why.is_empty() {
                "Waiting"
            } else {
                &job.why
            };
            (text.into(), String::new())
        }
        JobState::Done => ended("Done"),
        JobState::Failed => ended("Failed"),
        JobState::Stopped => ended("Stopped"),
    }
}

/// What is wrong with it, or why it cannot start.
fn remark(job: &Job) -> Option<Remark> {
    let (text, tone) = match () {
        () if !job.error.is_empty() => (&job.error, Tone::Bad),
        () if !job.warning.is_empty() => (&job.warning, Tone::Warn),
        () => return None,
    };
    Some(Remark { text: text.clone(), tone })
}

fn progress_of_batch(state: &State, entry: &Entry) -> Progress {
    let jobs = &entry.jobs;
    let part = |look, runs: &[&Job]| Part {
        look,
        runs: runs.len() as u32,
        percent: (runs.iter().map(|j| u32::from(j.percent)).sum::<u32>() / runs.len() as u32) as u8,
    };
    let parts = if jobs.len() <= STRIP {
        jobs.iter().map(|j| part(Look::of(j), &[j])).collect()
    } else {
        [Look::Done, Look::Failed, Look::Stopped, Look::Running, Look::Waiting, Look::Paused]
            .into_iter()
            .map(|look| (look, jobs.iter().copied().filter(|j| Look::of(j) == look).collect::<Vec<_>>()))
            .filter(|(_, runs)| !runs.is_empty())
            .map(|(look, runs)| part(look, &runs))
            .collect()
    };
    let count = |look| jobs.iter().filter(|j| Look::of(j) == look).count();
    let some = |n: usize, word: &str| if n > 0 { format!("{n} {word}") } else { String::new() };
    Progress {
        parts,
        percent: String::new(),
        text: if jobs.len() == entry.waiting.len() {
            words::listed([some(count(Look::Waiting), "waiting"), some(count(Look::Paused), "paused")])
        } else {
            words::listed([
                format!("{} of {} done", count(Look::Done), jobs.len()),
                some(entry.active.len(), "running"),
                some(count(Look::Failed), "failed"),
                some(count(Look::Stopped), "stopped"),
            ])
        },
        more: if !entry.is_open() { words::moment(entry.ended_at(), state.now) } else { String::new() },
        // A run that goes on wrongly matters more than one that is over.
        remark: jobs
            .iter()
            .filter(|j| !j.is_ended())
            .find_map(|j| remark(j))
            .or_else(|| (entry.look() == Look::Failed).then(|| jobs.iter().find_map(|j| remark(j))).flatten()),
    }
}
