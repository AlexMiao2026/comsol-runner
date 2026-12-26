//! One counting rule for progress reports and live job updates.
use super::{Job, JobState, RunCounts};
use crate::{State, words};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    All,
    Project(String),
    AllProjects,
    Batch(String),
}

pub fn is_offline(state: &State, job: &Job) -> bool {
    job.is_active() && job.machine.as_deref().and_then(|id| state.machine(id)).is_some_and(|m| !m.online)
}

pub fn has_project(state: &State, name: &str) -> bool {
    state.projects.iter().any(|p| p == name)
        || state.project_counts.contains_key(name)
        || state.jobs.iter().any(|j| j.project == name)
        || state.folders.iter().any(|f| f.project == name)
}

pub fn saved(state: &State, project: Option<&str>) -> Option<RunCounts> {
    match project {
        Some(name) => state.project_counts.get(name).copied(),
        None => state.run_counts,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finish {
    pub at: f64,
    /// This run or a reservation ahead of it uses the scheduler's default duration.
    pub provisional: bool,
}

pub fn summary<'a>(state: &State, project: Option<&'a str>, ends: Option<&HashMap<&str, Finish>>) -> Progress<'a> {
    let mut totals = Totals::new(saved(state, project));
    for job in state.jobs.iter().filter(|j| project.is_none_or(|name| j.project == name)) {
        totals.add(state, job, ends.and_then(|times| times.get(job.id.as_str()).copied()));
    }
    totals.finish(state, project, None, ends.is_some())
}

#[derive(Default, Serialize, Deserialize)]
struct Counts {
    running: u64,
    stopping: u64,
    offline: u64,
    waiting: u64,
    paused: u64,
    #[serde(flatten)]
    ended: RunCounts,
}

#[derive(Default)]
pub struct Totals {
    counts: Counts,
    history_included: bool,
    points: u128,
    estimated: u64,
    latest: f64,
    provisional: bool,
}

impl Totals {
    pub fn new(history: Option<RunCounts>) -> Self {
        Self {
            counts: Counts { ended: history.unwrap_or_default(), ..Counts::default() },
            history_included: history.is_some(),
            ..Self::default()
        }
    }

    pub fn add(&mut self, state: &State, job: &Job, finish: Option<Finish>) {
        let counts = &mut self.counts;
        match job.state {
            JobState::Waiting if job.paused => counts.paused += 1,
            JobState::Waiting => counts.waiting += 1,
            JobState::Running | JobState::Stopping => {
                self.points += u128::from(job.percent);
                if is_offline(state, job) {
                    counts.offline += 1;
                } else if job.state == JobState::Stopping {
                    counts.stopping += 1;
                } else {
                    counts.running += 1;
                }
            }
            // A short live list can overlap the engine's complete history.
            _ if self.history_included => return,
            JobState::Done => counts.ended.done += 1,
            JobState::Failed => counts.ended.failed += 1,
            JobState::Stopped => counts.ended.stopped += 1,
        }
        if let Some(end) = finish {
            self.estimated += 1;
            self.latest = self.latest.max(end.at);
            self.provisional |= end.provisional;
        }
    }

    pub fn finish<'a>(
        self,
        state: &State,
        project: Option<&'a str>,
        batch: Option<&'a str>,
        eta: bool,
    ) -> Progress<'a> {
        let c = self.counts;
        let remaining = c.running + c.stopping + c.offline + c.waiting + c.paused;
        let total = remaining + c.ended.total();
        let points = self.points + u128::from(c.ended.done) * 100;
        // Round down so that an unfinished queue cannot display 100%.
        let percent = (total > 0).then(|| (points * 100 / u128::from(total)) as f64 / 100.);
        let estimate = eta.then(|| {
            let (status, seconds, at) = if total == 0 {
                ("empty", None, None)
            } else if remaining == 0 {
                ("finished", Some(0), None)
            } else if self.estimated != remaining {
                ("unavailable", None, None)
            } else {
                let status = if self.provisional { "provisional" } else { "estimated" };
                (status, Some((self.latest - state.now).ceil() as u64), Some(self.latest))
            };
            Estimate { eta_status: status.into(), remaining_seconds: seconds, estimated_finish_at: at }
        });
        Progress {
            now: state.now,
            project: project.map(Cow::Borrowed),
            batch: batch.map(Cow::Borrowed),
            queue_paused: state.paused,
            percent,
            total,
            remaining,
            counts: c,
            estimate,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Estimate {
    eta_status: String,
    remaining_seconds: Option<u64>,
    estimated_finish_at: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress<'a> {
    now: f64,
    project: Option<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    batch: Option<Cow<'a, str>>,
    queue_paused: bool,
    percent: Option<f64>,
    total: u64,
    remaining: u64,
    #[serde(flatten)]
    counts: Counts,
    #[serde(flatten)]
    estimate: Option<Estimate>,
}

impl Progress<'_> {
    pub fn text(&self) -> String {
        let name = self.project.as_deref().unwrap_or("All projects");
        let batch = self.batch.as_deref().map_or_else(String::new, |id| format!("  {id}"));
        let percent = self.percent.map_or_else(|| "No runs".into(), |p| format!("{p}%"));
        let pause = if self.queue_paused { " (queue paused)" } else { "" };
        let time = match &self.estimate {
            None => String::new(),
            Some(Estimate { remaining_seconds: Some(s), estimated_finish_at: Some(at), eta_status }) => {
                format!("  About {s} s left, {eta_status} finish {}", words::stamp(*at))
            }
            Some(estimate) => format!("  ETA {}", estimate.eta_status),
        };
        let c = &self.counts;
        format!(
            "{name}{batch}{pause}  {percent}  {} of {} remaining  {} running, {} stopping, {} offline, {} waiting, {} paused, {} done, {} failed, {} stopped{time}",
            self.remaining,
            self.total,
            c.running,
            c.stopping,
            c.offline,
            c.waiting,
            c.paused,
            c.ended.done,
            c.ended.failed,
            c.ended.stopped
        )
    }
}
