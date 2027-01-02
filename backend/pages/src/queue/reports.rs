//! The live state omits logs and older submissions. Read both on demand and keep them off the watch stream.

use super::{Memory, Next, SolverChart, timeline};
use crate::shared::owner_work;
use comsolq_shared::queue::{Fixed, Job, JobState, Priority, RunRecord, Step};
use comsolq_shared::work::Action;
use comsolq_shared::{Answer, Request, State, words};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

const PAGE: usize = 60;
// The solver writes progress as well as cumulative timings to the same log.
const LOG_LINES: u32 = 512;

#[derive(Debug, Default)]
pub(super) struct Reports {
    history: Option<Request>,
    received: bool,
    before: Option<(i64, i64)>,
    archive: Vec<Vec<Job>>,
    limit: usize,
    /// Only loaded local timeline rows outside the watch. None marks a replaced job.
    local: HashMap<String, Option<Job>>,
    log: Option<LogKey>,
    show: Option<Request>,
    details: Option<Details>,
}

#[derive(Debug, PartialEq)]
struct LogKey {
    offsets: [u64; 2],
    id: String,
    start: Option<f64>,
    measured: Option<f64>,
    committed: Option<f64>,
    state: JobState,
    set: Fixed,
    priority: Priority,
    paused: bool,
    keep_model: Option<bool>,
    percent: u8,
    step: u32,
    stage: String,
    warning: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct Details {
    id: String,
    pub python: Option<comsolq_shared::python::PythonJob>,
    pub log: Vec<String>,
    #[serde(skip)]
    pub solver: Option<SolverChart>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(rename = "peakMemory")]
    pub peak: Option<f64>,
    #[serde(rename = "peakCommit")]
    pub peak_commit: Option<f64>,
    #[serde(rename = "initialMemory")]
    pub initial_memory: Option<f64>,
    #[serde(rename = "commitCap")]
    pub commit_cap: Option<f64>,
    pub note: Option<String>,
}

impl Memory {
    pub(super) fn jobs<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Job> {
        let cached = self.reports.local.values().flatten().filter(|_| !self.reports.received);
        state.jobs.iter().chain(self.reports.older(state)).chain(cached)
    }

    pub(super) fn show_log(&mut self, state: &State, force: bool) -> Next {
        let job = self.selected_id().and_then(|id| {
            let wanted = timeline::local_id(id).unwrap_or(id);
            self.jobs(state).find(|j| j.id == wanted)
        });
        let mut key = job.map(|job| LogKey {
            offsets: job.log_offsets,
            id: job.id.clone(),
            start: job.start,
            committed: job.in_use.as_ref().and_then(|usage| usage.commit),
            measured: job.in_use.as_ref().map(|usage| usage.memory),
            state: job.state,
            set: job.set.clone(),
            priority: job.priority,
            paused: job.paused,
            keep_model: job.keep_model,
            percent: job.percent,
            step: job.step.done,
            stage: job.stage.clone(),
            warning: job.warning.clone(),
        });
        let reports = &mut self.reports;
        match (&reports.log, &mut key) {
            (None, None) => return Next::Draw,
            (Some(old), Some(new)) if old.id == new.id && old.start == new.start => {
                // A lower live reading cannot raise the peak. Keep the log cached in that case.
                let commit = reports.details.as_ref().and_then(|details| details.peak_commit);
                if new.committed <= old.committed || new.committed <= commit {
                    new.committed = old.committed;
                }
                let peak = reports.details.as_ref().and_then(|details| details.peak);
                if new.measured <= old.measured || new.measured <= peak {
                    new.measured = old.measured;
                }
            }
            _ => reports.details = None,
        }
        if !force && reports.log == key {
            return Next::Draw;
        }
        reports.log = key;
        let Some(key) = &reports.log else {
            reports.show = None;
            return Next::Draw;
        };
        let request =
            owner_work(Action::Show { jobs: vec![key.id.clone()], lines: Some(LOG_LINES), follow: false }, false);
        reports.show = Some(request.clone());
        Next::Ask(request)
    }

    fn history_query(&self, before: Option<(i64, i64)>) -> Request {
        owner_work(
            Action::History {
                before,
                project: self.list_filters.project.clone(),
                state: self.list_filters.look.map(|look| look.word().into()),
                search: (!self.list_filters.find.trim().is_empty()).then(|| self.list_filters.find.trim().into()),
                last_seconds: None,
            },
            false,
        )
    }

    pub(super) fn history(&mut self) -> Next {
        self.all_ended = true;
        if self.reports.received && self.reports.before.is_none() {
            self.reports.limit += PAGE;
            return Next::Draw;
        }
        let request = self.history_query(self.reports.before.or(Some((i64::MAX, i64::MAX))));
        self.reports.received = false;
        self.reports.history = Some(request.clone());
        Next::Ask(request)
    }
}

impl Reports {
    pub fn load_local(&mut self, state: &State, runs: &[RunRecord]) -> Next {
        let live: HashSet<_> = state.jobs.iter().map(|job| &job.id).collect();
        let older: HashSet<_> =
            runs.iter().filter(|run| run.source.is_empty() && !live.contains(&run.id)).map(|run| &run.id).collect();
        self.local.retain(|id, _| older.contains(id));
        // The link coalesces Show requests. Never displace a log the owner asked for.
        if self.show.is_some() || older.len() == self.local.len() {
            return Next::Draw;
        }
        let jobs = runs
            .iter()
            .filter(|run| run.source.is_empty() && older.contains(&run.id) && !self.local.contains_key(&run.id))
            .take(PAGE)
            .map(|run| run.id.clone())
            .collect();
        let request = owner_work(Action::Show { jobs, lines: None, follow: false }, false);
        self.show = Some(request.clone());
        Next::Ask(request)
    }

    pub fn filters_changed(&self, memory: &Memory) -> bool {
        self.history.as_ref().is_some_and(|query| {
            let Request::Work(work) = query else { return true };
            let Action::History { before, .. } = work.action else { return true };
            *query != memory.history_query(before)
        })
    }

    pub fn clear_history(&mut self) {
        self.history = None;
        self.before = None;
        self.received = false;
        self.archive.clear();
        self.limit = 0;
    }

    fn groups<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Vec<Job>> {
        let known: HashSet<_> =
            if self.archive.is_empty() { HashSet::new() } else { state.jobs.iter().map(Job::submission).collect() };
        self.archive.iter().filter(move |group| !known.contains(group[0].submission()))
    }

    pub fn older<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Job> {
        self.groups(state).take(self.limit).flatten()
    }

    pub fn more(&self, state: &State) -> String {
        match () {
            () if self.history.is_none() && !state.projects.is_empty() => "Show full history".into(),
            () if self.received && (self.before.is_some() || self.groups(state).nth(self.limit).is_some()) => {
                "Show older jobs".into()
            }
            _ => String::new(),
        }
    }

    pub fn details(&self, job: &Job) -> Option<&Details> {
        self.details.as_ref().filter(|d| d.id == job.id && self.log.as_ref().is_some_and(|k| k.start == job.start))
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Work(work) = request else { return false };
        let data = match answer {
            Answer::Report(report) if report.code == 0 => Some(&report.data["jobs"]),
            _ => None,
        };
        match &work.action {
            Action::Show { jobs, lines, .. } => {
                if self.show.as_ref() != Some(request) {
                    return true;
                }
                self.show = None;
                let Some(data) = data else { return false };
                if lines.is_none() {
                    let Ok(records) = Vec::<Archived>::deserialize(data) else { return false };
                    // Show follows replacements. Never attach a successor's actions to the original.
                    let mut ended: HashMap<_, _> =
                        groups(records).into_iter().flatten().map(|job| (job.id.clone(), job)).collect();
                    for id in jobs {
                        self.local.insert(id.clone(), ended.remove(id));
                    }
                    return true;
                }
                let Ok(mut details) = Details::deserialize(&data[0]) else { return false };
                if self.log.as_ref().is_some_and(|key| key.id == details.id) {
                    if details.python.is_none() {
                        details.solver = SolverChart::from_log(&details.log);
                    }
                    details.events.reverse();
                    self.details = Some(details);
                }
                true
            }
            Action::History { .. } => {
                if self.history.as_ref() != Some(request) || self.received {
                    return true;
                }
                let Some(jobs) = data.and_then(|data| Vec::<Archived>::deserialize(data).ok()) else {
                    self.clear_history();
                    return false;
                };
                let Answer::Report(report) = answer else { return false };
                self.before = <(i64, i64)>::deserialize(&report.data["before"]).ok();
                let mut known: HashSet<_> = self.archive.iter().map(|row| row[0].submission().to_string()).collect();
                self.archive
                    .extend(groups(jobs).into_iter().filter(|row| known.insert(row[0].submission().to_string())));
                self.received = true;
                self.limit += PAGE;
                true
            }
            Action::Again { jobs, .. } if data.is_some() => {
                for id in jobs {
                    self.local.remove(id);
                }
                self.clear_history();
                false
            }
            _ => false,
        }
    }
}

/// History contains the last attempt, without the live plan, GPU or notification fields.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Archived {
    id: String,
    experiment: Option<comsolq_shared::experiment::Experiment>,
    attempt: Option<i64>,
    #[serde(default = "comsolq_shared::queue::default_retries")]
    retries: u32,
    #[serde(default)]
    retries_used: u32,
    name: String,
    project: String,
    agent: String,
    file: String,
    params: serde_json::Map<String, serde_json::Value>,
    state: JobState,
    priority: Priority,
    start: Option<f64>,
    ended_at: Option<f64>,
    machine: Option<String>,
    cores: Option<u32>,
    memory: Option<f64>,
    requested_memory: Option<f64>,
    error: Option<String>,
    detail: Option<String>,
    note: Option<String>,
}

impl Archived {
    fn job(self) -> Job {
        let batch = self.id.split_once('.').map(|(id, _)| id.to_owned());
        let python = comsolq_shared::python::is_script(&self.file);
        let params = self
            .params
            .into_iter()
            .map(|(name, value)| {
                let value = match value.as_str() {
                    Some(v) if python => v.to_owned(),
                    Some(v) => v.replace('[', " ").replace(']', ""),
                    None => value.to_string(),
                };
                (name, value)
            })
            .collect();
        Job {
            id: self.id,
            experiment: self.experiment,
            batch,
            name: self.name,
            project: self.project,
            agent: self.agent,
            file: self.file,
            params,
            own: vec![],
            state: self.state,
            attempts: self.attempt.unwrap_or_default(),
            retries: self.retries,
            retries_used: self.retries_used,
            paused: false,
            restart_after: None,
            priority: self.priority,
            order: 0,
            keep_model: None,
            set: Fixed { memory: self.requested_memory.map(|n| n.ceil() as u32), ..Default::default() },
            machine: self.machine,
            cores: self.cores,
            memory: self.memory.map(|gb| gb.ceil() as u32),
            gpu: false,
            can_use_gpu: false,
            start: self.start,
            end: self.ended_at,
            ended_at: self.ended_at,
            percent: if self.state == JobState::Done { 100 } else { 0 },
            step: Step { word: String::new(), done: 0, total: None },
            stage: String::new(),
            in_use: None,
            why: self.note.unwrap_or_default(),
            holds: vec![],
            error: words::listed([self.error.unwrap_or_default(), self.detail.unwrap_or_default()]),
            warning: String::new(),
            log_offsets: [0; 2],
            log: vec![],
            told_at: None,
        }
    }
}

fn groups(records: Vec<Archived>) -> Vec<Vec<Job>> {
    let mut groups: Vec<Vec<Job>> = Vec::new();
    let mut positions = HashMap::new();
    for record in records {
        let job = record.job();
        let index = *positions.entry(job.submission().to_owned()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[index].push(job);
    }
    // A partly ended batch is always present in the live state, with all its runs.
    groups.retain(|group| group.iter().all(Job::is_ended));
    for group in groups.iter_mut().filter(|group| group[0].batch.is_some()) {
        let files = group.iter().any(|job| job.file != group[0].file);
        let varied: HashSet<_> = group[0]
            .params
            .iter()
            .filter(|param| group.iter().any(|j| !j.params.contains(param)))
            .map(|(name, _)| name.clone())
            .collect();
        for job in group {
            if files {
                job.own.push(("file".into(), job.file.clone()));
            }
            job.own.extend(job.params.iter().filter(|(name, _)| varied.contains(name)).cloned());
            if job.own.is_empty() {
                job.own.push(("Run".into(), job.id.clone()));
            }
        }
    }
    groups
}
