//! The live state omits logs and older submissions. Read both on demand and keep them off the watch stream.

use super::{Memory, Next};
use crate::shared::owner_work;
use comsolq_shared::queue::{Job, JobState, Priority, RunRecord, Step};
use comsolq_shared::work::Action;
use comsolq_shared::{Answer, Request, State, words};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

const PAGE: usize = 60;
const LOG_LINES: u32 = 80;

#[derive(Debug, Default)]
pub(super) struct Reports {
    history: Option<Request>,
    received: bool,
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
    id: String,
    state: JobState,
    percent: u8,
    step: u32,
    stage: String,
    warning: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct Details {
    id: String,
    pub log: Vec<String>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(rename = "peakMemory")]
    pub peak: Option<f64>,
    pub note: Option<String>,
}

impl Memory {
    pub(super) fn jobs<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a Job> {
        let cached = self.reports.local.values().flatten().filter(|_| !self.reports.received);
        state.jobs.iter().chain(self.reports.older(state)).chain(cached)
    }

    pub(super) fn show_log(&mut self, state: &State, force: bool) -> Next {
        let wanted = self.run.as_ref().or(self.open.as_ref());
        let key = self.jobs(state).find(|j| Some(&j.id) == wanted).map(|job| LogKey {
            id: job.id.clone(),
            state: job.state,
            percent: job.percent,
            step: job.step.done,
            stage: job.stage.clone(),
            warning: job.warning.clone(),
        });
        let reports = &mut self.reports;
        if !force && reports.log == key {
            return Next::Draw;
        }
        if reports.log.as_ref().map(|k| &k.id) != key.as_ref().map(|k| &k.id) {
            reports.details = None;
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

    fn history_query(&self) -> Request {
        owner_work(
            Action::History {
                project: self.project.clone(),
                state: self.look.map(|look| look.word().into()),
                search: (!self.find.trim().is_empty()).then(|| self.find.trim().into()),
                last_seconds: None,
            },
            false,
        )
    }

    pub(super) fn history(&mut self) -> Next {
        self.all_ended = true;
        if self.reports.received {
            self.reports.limit += PAGE;
            return Next::Draw;
        }
        let request = self.history_query();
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
        self.history.as_ref().is_some_and(|query| *query != memory.history_query())
    }

    pub fn clear_history(&mut self) {
        self.history = None;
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
            () if self.received && self.groups(state).nth(self.limit).is_some() => "Show older jobs".into(),
            _ => String::new(),
        }
    }

    pub fn details(&self, job: &Job) -> Option<&Details> {
        self.details.as_ref().filter(|d| d.id == job.id)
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
                let Ok(details) = Details::deserialize(&data[0]) else { return false };
                if self.log.as_ref().is_some_and(|key| key.id == details.id) {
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
                self.archive = groups(jobs);
                self.received = true;
                self.limit = PAGE;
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
    error: Option<String>,
    detail: Option<String>,
    note: Option<String>,
}

impl Archived {
    fn job(self) -> Job {
        let batch = self.id.split_once('.').map(|(id, _)| id.to_owned());
        let params = self
            .params
            .into_iter()
            .map(|(name, value)| {
                let value = value.as_str().map_or_else(|| value.to_string(), |v| v.replace('[', " ").replace(']', ""));
                (name, value)
            })
            .collect();
        Job {
            id: self.id,
            batch,
            name: self.name,
            project: self.project,
            agent: self.agent,
            file: self.file,
            params,
            own: vec![],
            state: self.state,
            paused: false,
            restart_after: None,
            priority: self.priority,
            order: 0,
            keep_model: None,
            set: Default::default(),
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
            error: words::listed([self.error.unwrap_or_default(), self.detail.unwrap_or_default()]),
            warning: String::new(),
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
