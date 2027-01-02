//! Show experiments individually and group legacy submissions where their controls agree.

pub(super) use super::Row;
use super::controls::{self, Location};
use super::{Look, Memory, Param, Part, Progress, QueueFieldKind, detail, fits, job_hue, last_seen, machine_name};
use crate::shared::{Remark, System, Tone};
use comsolq_shared::queue::{Candidate, Job, JobState, Priority};
use comsolq_shared::{State, words};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const ENDED_FIRST: usize = 6;
/// With more runs than this the strip puts them together by state.
const STRIP: usize = 60;

/// Index batches and candidates once per view for row labels, resource choices and bulk edits.
pub(super) struct Data<'a> {
    pub state: &'a State,
    pub candidates: HashMap<&'a str, &'a Candidate>,
    /// History reports omit GPU and notification fields, even for local jobs.
    pub live: HashSet<&'a str>,
    batch_names: HashMap<&'a str, &'a str>,
}

impl<'a> Data<'a> {
    pub fn new(state: &'a State) -> Self {
        Self {
            state,
            candidates: state.next_up.iter().map(|item| (item.id.as_str(), item)).collect(),
            live: state.jobs.iter().map(|job| job.id.as_str()).collect(),
            batch_names: state.batches.iter().map(|batch| (batch.id.as_str(), batch.name.as_str())).collect(),
        }
    }
}

pub(super) struct List {
    pub rows: Vec<Row>,
    pub more: String,
    pub nothing: String,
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
        // A historical batch may be only partly linked. A remaining batch row must
        // never offer actions on siblings that are now displayed separately.
        let jobs: Vec<_> = jobs.collect();
        let split: HashSet<_> =
            jobs.iter().filter(|j| j.experiment.is_some()).filter_map(|j| j.batch.as_deref()).collect();
        let mut entries: Vec<Self> = Vec::new();
        let mut indices = HashMap::new();
        for job in jobs {
            let id = if split.contains(job.submission()) { &job.id } else { job.submission() };
            let index = *indices.entry(id).or_insert_with(|| {
                entries.push(Self { id, jobs: vec![], active: vec![], waiting: vec![] });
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

pub(super) fn matches_jobs(filters: &super::Filters, jobs: &[&Job]) -> bool {
    let job = jobs[0];
    if filters.project.as_ref().is_some_and(|project| job.project != *project) {
        return false;
    }
    if filters.look.is_some_and(|look| !jobs.iter().any(|j| fits(look, j))) {
        return false;
    }
    if filters.find.is_empty() {
        return true;
    }
    let mut text = [job.submission(), &job.name, &job.project, &job.agent].join(" ");
    for job in jobs {
        text.extend([" ", &job.id, " ", &job.file, " ", job.runtime()]);
        text.extend(job.params.iter().flat_map(|(name, value)| [" ", name, " ", value]));
    }
    super::matches_run(&filters.find, &text, job.experiment.as_ref().map(|e| e.display_id.as_str()))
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
    let mut open: Vec<_> =
        waiting_entries(state).into_iter().filter(|e| matches_jobs(&memory.list_filters, &e.jobs)).collect();
    sort_open(&mut open);
    open
}

pub(super) fn sort_open(open: &mut [Entry]) {
    open.sort_by(|a, b| match (a.active.first(), b.active.first()) {
        (Some(a), Some(b)) => a.start.unwrap_or(0.0).total_cmp(&b.start.unwrap_or(0.0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => queue_order(a.waiting[0], b.waiting[0]),
    });
}

pub(super) fn waiting(memory: &Memory, data: &Data) -> List {
    let state = data.state;
    let mut previous = None;
    let rows: Vec<_> = open(memory, state)
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let mut item = row(memory, data, entry, Some(index as u32 + 1));
            let priority = entry.waiting[0].priority;
            item.boundary = previous.replace(priority).is_some_and(|last| last != priority);
            item
        })
        .collect();
    let nothing = if !rows.is_empty() {
        ""
    } else if state.jobs.iter().any(|job| job.is_waiting()) {
        "No queued jobs match."
    } else {
        "No jobs queued."
    };
    List { rows, more: String::new(), nothing: nothing.into() }
}

pub(super) fn active(memory: &Memory, data: &Data, filter: bool) -> Vec<Row> {
    let mut jobs = data
        .state
        .jobs
        .iter()
        .filter(|job| job.is_active() && (!filter || memory.list_filters.matches_job(data.state, job)))
        .collect::<Vec<_>>();
    jobs.sort_by(|a, b| a.start.unwrap_or_default().total_cmp(&b.start.unwrap_or_default()));
    jobs.into_iter().map(|job| row(memory, data, &Entry::single(job), None)).collect()
}

pub(super) fn selected(memory: &Memory, data: &Data) -> Option<Row> {
    let id = memory.selected_id()?;
    let job = data
        .state
        .jobs
        .iter()
        .find(|job| job.id == id && job.is_active() && memory.list_filters.matches_job(data.state, job))?;
    Some(row(memory, data, &Entry::single(job), None))
}

/// What runs comes first, then what waits in the order of the queue, then what has ended, newest first.
pub(super) fn all(memory: &Memory, data: &Data) -> List {
    let state = data.state;
    let (mut open, mut ended): (Vec<_>, Vec<_>) = Entry::all(state.jobs.iter())
        .into_iter()
        .filter(|e| matches_jobs(&memory.list_filters, &e.jobs))
        .partition(Entry::is_open);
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
    if !memory.all_ended && memory.list_filters.look.is_none() && memory.list_filters.find.is_empty() {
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
            row(memory, data, entry, waits.then_some(place))
        })
        .collect();
    List { rows, more, nothing: nothing.into() }
}

fn next_up(data: &Data, entry: &Entry) -> (String, String) {
    if entry.waiting.is_empty() {
        return ("—".into(), String::new());
    }
    let next: Vec<_> = entry.waiting.iter().filter_map(|job| data.candidates.get(job.id.as_str())).collect();
    let Some(first) = next.first() else {
        return ("—".into(), "Outside the next group of queued jobs.".into());
    };
    let label = if entry.is_batch() {
        format!("{} of {}", next.len(), entry.waiting.len())
    } else {
        machine_name(data.state, &first.machine)
    };
    let lines =
        next.iter().map(|run| format!("{} could run next on {}", run.id, machine_name(data.state, &run.machine)));
    (label, lines.collect::<Vec<_>>().join("\n"))
}

fn description(entry: &Entry, runtime: &str) -> (String, String) {
    let first = entry.jobs[0];
    let mut seen = HashSet::new();
    let files: Vec<_> =
        entry.jobs.iter().map(|j| j.file.as_str()).filter(|f| !f.is_empty() && seen.insert(*f)).collect();
    let subtitle = match files.as_slice() {
        [] => first.project.clone(),
        [one] => one.to_string(),
        [one, rest @ ..] => format!("{one} +{} more", rest.len()),
    };
    let about = first
        .experiment
        .iter()
        .map(|e| e.display_id.as_str())
        .chain([entry.id, runtime])
        .chain(files)
        .chain([first.project.as_str(), first.agent.as_str()])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    (format!("{runtime} · {subtitle}"), about)
}

pub(super) fn row(memory: &Memory, data: &Data, entry: &Entry, place: Option<u32>) -> Row {
    let state = data.state;
    let first = entry.jobs[0];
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
    let runtime = super::runtime(first.is_python());
    let (subtitle, about) = description(entry, runtime);
    let (next_up, next_hint) = next_up(data, entry);
    let controls = controls::view(data, &entry.jobs, Some(entry.id), Location::Row);
    let selected = |kind| {
        controls
            .fields
            .iter()
            .find(|field| field.kind == kind)
            .and_then(|field| field.options.iter().find(|o| o.picked))
            .map(|o| o.name.clone())
    };
    let cores = selected(QueueFieldKind::Cores)
        .unwrap_or_else(|| shown[0].cores.map_or_else(|| "—".into(), |n| words::plural(n, "core") + each));
    let memory_text = selected(QueueFieldKind::Memory)
        .unwrap_or_else(|| shown[0].memory.map_or_else(|| "—".into(), |n| format!("{n} GB{each}")));
    let current = shown[0];
    let system = target_id(current)
        .filter(|id| shown.iter().all(|job| target_id(job) == Some(*id)))
        .and_then(|id| state.machine(id))
        .filter(|machine| !machine.system.is_empty())
        .map(|machine| System::of(&machine.system));
    let gpu_text = selected(QueueFieldKind::Gpu).unwrap_or_else(|| {
        if current.is_waiting()
            || current.is_python()
            || current.start.is_none()
            || !data.live.contains(current.id.as_str())
        {
            "—".into()
        } else if current.gpu {
            "On".into()
        } else {
            "Off".into()
        }
    });
    let priority_text = selected(QueueFieldKind::Priority).unwrap_or_else(|| priority(current.priority).into());
    let start = current.start.filter(|_| !current.is_waiting());
    let end = current.ended_at.filter(|_| current.is_ended());
    let seen = last_seen(state, current);
    let (started, ended, elapsed, mut time_hint) = times(start, end, seen.unwrap_or(state.now), current.is_active());
    if let Some(seen) = seen {
        time_hint = format!("Started {} · Last seen {}", start.map_or("—".into(), words::stamp), words::stamp(seen));
    }
    let status = match current.state {
        _ if seen.is_some() => "Last seen",
        JobState::Stopping => "Stopping",
        JobState::Running if !entry.is_batch() && !current.stage.is_empty() => current.stage.as_str(),
        JobState::Running if !entry.is_batch() && !current.is_python() => "Solving",
        _ => entry.look().label(),
    };
    Row {
        id: entry.id.into(),
        display_id: if entry.is_batch() { entry.id } else { first.display_id() }.into(),
        experiment_group: super::experiment_group(first.experiment.as_ref()),
        project: first.project.clone(),
        runtime: runtime.into(),
        name: data.batch_names.get(entry.id).copied().unwrap_or(&first.name).to_owned(),
        subtitle,
        about,
        hue: job_hue(entry.id),
        look: entry.look(),
        place,
        ticked: (!entry.waiting.is_empty()).then(|| memory.ticked.contains(entry.id)),
        movable: place.is_some(),
        archive: false,
        resume: if entry.look() != Look::Paused {
            String::new()
        } else if first.priority == Priority::Cutoff {
            cutoff_notice(state, first)
        } else {
            "Allow this job to start".into()
        },
        controls,
        file,
        params,
        machine: machines.join(", "),
        system,
        last_seen: seen.is_some(),
        cores,
        memory: memory_text,
        gpu_text,
        started,
        ended,
        elapsed,
        time_hint,
        status: status.into(),
        next_up,
        next_hint,
        boundary: false,
        priority: priority_text,
        priority_hue: priority_hue(Some(shown[0].priority)),
        progress: if entry.is_batch() { progress_of_batch(state, entry) } else { progress_of_job(state, first) },
        preview: vec![],
        detail: (memory.selected_id() == Some(entry.id)
            || (memory.open.as_deref() == Some(entry.id)
                && entry.jobs.iter().any(|job| Some(&job.id) == memory.run.as_ref())))
        .then(|| detail::view(memory, data, entry)),
    }
}

pub(super) fn times(start: Option<f64>, end: Option<f64>, now: f64, active: bool) -> (String, String, String, String) {
    let stamp = |time: Option<f64>| time.map_or_else(|| "—".into(), words::stamp);
    let (from, to) = (stamp(start), stamp(end));
    let hint = format!("{from} – {}", if active { "Now" } else { &to });
    let elapsed = start.zip(end.or(active.then_some(now))).map_or_else(
        || "—".into(),
        |(a, b)| {
            let seconds = (b.floor() - a.floor()).max(0.0) as u64;
            let short = format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60);
            if seconds >= 3600 { format!("{}:{short}", seconds / 3600) } else { short }
        },
    );
    let clock = |stamp: String| stamp.split_once(' ').map_or(stamp.clone(), |(_, time)| time.into());
    (clock(from), clock(to), elapsed, hint)
}

pub(super) fn cutoff_notice(state: &State, job: &Job) -> String {
    let host = job.set.machine.as_ref().map_or_else(|| "one eligible computer".into(), |id| machine_name(state, id));
    format!("Cutoff may interrupt lower-priority jobs on {host}. Interrupted jobs restart from scratch.")
}

fn target_id(job: &Job) -> Option<&str> {
    if job.is_waiting() { job.set.machine.as_deref() } else { job.machine.as_deref() }
}

pub(super) fn target(state: &State, job: &Job) -> String {
    let fallback = if job.is_waiting() { "Any computer" } else { "Unassigned" };
    target_id(job).map_or_else(|| fallback.into(), |id| machine_name(state, id))
}

pub(super) fn priority(priority: Priority) -> &'static str {
    match priority {
        Priority::Cutoff => "Cutoff",
        Priority::High => "High",
        Priority::Medium => "Mid",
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

/// Show varying batch parameters first, in submission order.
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
        percent: if job.is_active() && (job.stage.is_empty() || job.percent > 0) {
            format!("{}%", job.percent)
        } else {
            String::new()
        },
        text,
        more,
        remark: remark(job),
    }
}

fn time(state: &State, job: &Job) -> (String, String) {
    if let Some(seen) = last_seen(state, job) {
        let status = if job.state == JobState::Stopping { "Stopping" } else { "Running" };
        return (format!("Last seen {}", words::stamp(seen)), format!("{status} · {}", detail::progress(job)));
    }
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
            job.start.map_or("Running".into(), |start| format!("{} elapsed", words::span(state.now - start))),
            String::new(),
        ),
        JobState::Waiting => {
            let text = if job.paused {
                "Paused"
            } else if job.why.is_empty() {
                "Queued"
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
            let runs = words::plural(jobs.len() as i64, "run");
            let paused = count(Look::Paused);
            if paused == 0 { format!("{runs} queued") } else { format!("{runs}, {paused} paused") }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::example::Example;

    #[test]
    fn missing_gpu_history_is_distinct_from_a_known_off_setting() {
        let mut state = Example::load().state;
        let mut job = state.jobs.remove(state.jobs.iter().position(|job| job.is_active()).unwrap());
        job.state = JobState::Done;
        job.ended_at = Some(state.now);
        job.gpu = false;
        let gpu =
            |state: &State, job: &Job| row(&Memory::default(), &Data::new(state), &Entry::single(job), None).gpu_text;
        assert_eq!(gpu(&state, &job), "—");
        state.jobs.push(job);
        let index = state.jobs.len() - 1;
        assert_eq!(gpu(&state, &state.jobs[index]), "Off");
        state.jobs[index].gpu = true;
        assert_eq!(gpu(&state, &state.jobs[index]), "On");
    }
}
