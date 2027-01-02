//! The job fields and ordering shared by live watches and replay.
use super::progress::{Progress, is_offline};
use super::{Hold, Job, JobState, Priority, Step};
use crate::State;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

// Save the current readings in a status event, but a new sample alone is not a status change.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
struct Holds<'a>(Cow<'a, [Hold]>);

impl Holds<'_> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl PartialEq for Holds<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().zip(other.0.iter()).all(|(a, b)| {
                a.machine == b.machine
                    && a.gpu == b.gpu
                    && a.blocking_job == b.blocking_job
                    && a.reason.without_sample() == b.reason.without_sample()
            })
    }
}

// Omit fluctuating resource samples and predicted times. These fields define a status change.
#[derive(PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status<'a> {
    pub id: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<Cow<'a, str>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<Cow<'a, crate::experiment::Experiment>>,
    pub batch: Option<Cow<'a, str>>,
    pub name: Cow<'a, str>,
    pub project: Cow<'a, str>,
    pub state: JobState,
    pub paused: bool,
    pub offline: bool,
    pub percent: u8,
    pub stage: Cow<'a, str>,
    pub step: Cow<'a, Step>,
    pub machine: Option<Cow<'a, str>>,
    pub priority: Priority,
    pub start: Option<f64>,
    pub ended_at: Option<f64>,
    pub restart_after: Option<Cow<'a, str>>,
    pub why: Cow<'a, str>,
    #[serde(default, skip_serializing_if = "Holds::is_empty")]
    holds: Holds<'a>,
    pub warning: Cow<'a, str>,
    pub error: Cow<'a, str>,
}

impl<'a> Status<'a> {
    pub fn of(state: &State, job: &'a Job) -> Self {
        let mut holds = Cow::Borrowed(job.holds.as_slice());
        if !holds.is_sorted_by(|a, b| a.key() <= b.key()) {
            holds.to_mut().sort_unstable_by(|a, b| a.key().cmp(&b.key()));
        }
        Self {
            id: Cow::Borrowed(&job.id),
            runtime: Some(Cow::Borrowed(job.runtime())),
            experiment: job.experiment.as_ref().map(Cow::Borrowed),
            batch: job.batch.as_deref().map(Cow::Borrowed),
            name: Cow::Borrowed(&job.name),
            project: Cow::Borrowed(&job.project),
            state: job.state,
            paused: job.paused,
            offline: is_offline(state, job),
            percent: job.percent,
            stage: Cow::Borrowed(&job.stage),
            step: Cow::Borrowed(&job.step),
            machine: job.machine.as_deref().map(Cow::Borrowed),
            priority: job.priority,
            start: job.start,
            ended_at: job.ended_at,
            restart_after: job.restart_after.as_deref().map(Cow::Borrowed),
            why: Cow::Borrowed(&job.why),
            holds: Holds(holds),
            warning: Cow::Borrowed(&job.warning),
            error: Cow::Borrowed(&job.error),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Frame<'a> {
    #[serde(rename = "type")]
    pub kind: Cow<'a, str>,
    pub progress: Progress<'a>,
    pub jobs: Vec<Status<'a>>,
    pub removed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replayed: bool,
}

pub struct Delta {
    pub same_order: bool,
    pub changed: Vec<usize>,
    pub removed: Vec<(String, String)>,
}

/// Most updates keep all positions. A retry can reuse a position with a new
/// ID, so only use the index directly when all IDs and projects still match.
pub fn changes(before: Option<&State>, next: &State, project: Option<&str>) -> Delta {
    let includes = |job: &Job| project.is_none_or(|name| job.project == name);
    if let Some(old) = before
        && old.jobs.len() == next.jobs.len()
        && old.jobs.iter().zip(&next.jobs).all(|(a, b)| a.id == b.id && a.project == b.project)
    {
        let changed = old
            .jobs
            .iter()
            .zip(&next.jobs)
            .enumerate()
            .filter_map(|(i, (a, b))| (includes(b) && Status::of(old, a) != Status::of(next, b)).then_some(i))
            .collect();
        return Delta { same_order: true, changed, removed: vec![] };
    }
    let mut previous = HashMap::new();
    if let Some(old) = before {
        for job in old.jobs.iter().filter(|job| includes(job)) {
            previous.insert(job.id.as_str(), job);
        }
    }
    let mut changed = Vec::new();
    for (i, job) in next.jobs.iter().enumerate().filter(|(_, job)| includes(job)) {
        let prior = previous.remove(job.id.as_str()).zip(before).map(|(j, state)| Status::of(state, j));
        if prior != Some(Status::of(next, job)) {
            changed.push(i);
        }
    }
    let mut removed: Vec<_> = previous.into_values().map(|job| (job.id.clone(), job.project.clone())).collect();
    removed.sort_unstable();
    Delta { same_order: false, changed, removed }
}
