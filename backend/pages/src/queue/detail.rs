//! An open job: the runs of a batch as tiles, and the parameters, facts and log of one run.

use super::controls::{self, Location, QueueControls};
use super::list::{Entry, Param};
use super::{Look, Memory, machine_name};
use crate::shared::{Fact, Remark, Tone};
use comsolq_shared::queue::Job;
use comsolq_shared::{State, words};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Detail {
    /// Only of a batch.
    pub runs: Option<Runs>,
    /// Of a job, or of the run that was picked.
    pub facts: Option<Facts>,
    pub controls: QueueControls,
}

/// Two parameters make a table with one of them on each side. Otherwise `columns` and `sides` are empty.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Runs {
    pub corner: String,
    pub columns: Vec<String>,
    pub sides: Vec<String>,
    /// Row by row.
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Tile {
    pub run: String,
    /// What is different in it. In a table it stands on the sides.
    pub name: String,
    pub text: String,
    pub look: Look,
    pub percent: u8,
    pub warned: bool,
    pub picked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Facts {
    pub title: String,
    pub params: Vec<Param>,
    pub run: Vec<Fact>,
    pub remark: Option<Remark>,
    /// Empty: nothing yet.
    pub log: String,
    pub events: Vec<String>,
}

pub(super) fn view(memory: &Memory, state: &State, entry: &Entry) -> Detail {
    if !entry.is_batch() {
        return Detail {
            runs: None,
            facts: Some(facts(memory, state, entry.jobs[0], "Parameters".into())),
            controls: controls::view(state, &entry.jobs, Some(entry.id), Location::Detail),
        };
    }
    let picked = entry.jobs.iter().find(|j| memory.run.as_ref() == Some(&j.id));
    Detail {
        runs: Some(runs(memory, entry)),
        facts: picked.map(|job| facts(memory, state, job, format!("Parameters of {}", job.id))),
        controls: match picked {
            Some(job) => controls::view(state, &[*job], Some(&job.id), Location::Run),
            None => controls::view(state, &entry.jobs, Some(entry.id), Location::Detail),
        },
    }
}

fn runs(memory: &Memory, entry: &Entry) -> Runs {
    let names: Vec<&str> = entry.jobs[0].own.iter().map(|(name, _)| name.as_str()).collect();
    let values = |i: usize| {
        let mut all: Vec<String> = Vec::new();
        for (_, value) in entry.jobs.iter().filter_map(|j| j.own.get(i)) {
            if !all.contains(value) {
                all.push(value.clone());
            }
        }
        all
    };
    let (sides, columns) = if names.len() == 2 { (values(0), values(1)) } else { (vec![], vec![]) };
    let table = !columns.is_empty() && sides.len() * columns.len() == entry.jobs.len();
    Runs {
        corner: if table { names.join(" \\ ") } else { String::new() },
        columns: if table { columns } else { vec![] },
        sides: if table { sides } else { vec![] },
        tiles: entry
            .jobs
            .iter()
            .map(|job| Tile {
                run: job.id.clone(),
                name: words::listed(job.own.iter().map(|(_, value)| value)),
                text: tile_text(job),
                look: Look::of(job),
                percent: job.percent,
                warned: !job.warning.is_empty(),
                picked: memory.run.as_ref() == Some(&job.id),
            })
            .collect(),
    }
}

fn tile_text(job: &Job) -> String {
    match (Look::of(job), job.start) {
        (Look::Running, _) => format!("{}%", job.percent),
        (Look::Done, Some(start)) => words::span(job.ended_at.unwrap_or(start) - start),
        (look, _) => look.word().into(),
    }
}

fn facts(page: &Memory, state: &State, job: &Job, title: String) -> Facts {
    let details = page.reports.details(job);
    let archived = !state.jobs.iter().any(|live| live.id == job.id);
    let fact = |name: &str, value: String| Fact { name: name.into(), value };
    let ran = !job.is_waiting() && job.start.is_some();
    let step = |done: u32| match job.step.total {
        Some(total) => format!("{} {} of {total}", job.step.word, done.min(total)),
        None => format!("{} {done}", job.step.word),
    };
    let memory = |gb: u32| match &job.in_use {
        Some(now) => format!("{} in use, {gb} GB booked", words::gb(now.memory)),
        None => format!("{gb} GB booked"),
    };
    let mut run = vec![
        fact("File", job.file.clone()),
        fact(
            "Computer",
            match &job.machine {
                _ if job.is_waiting() => super::list::target(state, job),
                Some(id) => words::listed([
                    machine_name(state, id),
                    job.cores.map_or(String::new(), |n| words::plural(n, "core")),
                    if job.gpu { "GPU".into() } else { String::new() },
                ]),
                None => "Unassigned".into(),
            },
        ),
        match job.start {
            Some(start) if ran => fact("Started", words::moment(start, state.now)),
            _ => fact("Status", Look::of(job).word().into()),
        },
        fact("Priority", super::list::priority(job.priority).into()),
        fact("Memory", job.memory.map_or("unknown".into(), memory)),
    ];
    if ran {
        run.push(if archived {
            fact("Status", Look::of(job).word().into())
        } else if !job.stage.is_empty() {
            fact("Progress", job.stage.clone())
        } else {
            fact("Progress", step(job.step.done + u32::from(job.is_active())))
        });
    }
    if let (Look::Done, Some(kept)) = (Look::of(job), job.keep_model) {
        run.push(fact("Solved model", if kept { "kept" } else { "not kept" }.into()));
    }
    if let Some(peak) = details.and_then(|d| d.peak) {
        run.push(fact("Peak memory", words::gb(peak)));
    }
    if let Some(note) = details.and_then(|d| d.note.as_ref()).filter(|note| **note != job.why) {
        run.push(fact("Note", note.clone()));
    }
    run.push(fact(
        "Agent",
        match job.told_at {
            Some(at) => format!("{} told {}", job.agent, words::moment(at, state.now)),
            None if archived => job.agent.clone(),
            None => format!(
                "{} is told {}",
                job.agent,
                if job.batch.is_some() { "when all runs have ended" } else { "at the end" }
            ),
        },
    ));
    let remark = [(&job.error, Tone::Bad), (&job.warning, Tone::Warn), (&job.why, Tone::Plain)]
        .into_iter()
        .find(|(text, _)| !text.is_empty());
    Facts {
        title,
        params: job
            .params
            .iter()
            .map(|(name, value)| Param { name: name.clone(), value: value.clone(), varies: false })
            .collect(),
        run,
        remark: remark.map(|(text, tone)| Remark { text: text.clone(), tone }),
        log: details.map_or(&job.log, |d| &d.log).join("\n"),
        events: details.map(|d| d.events.clone()).unwrap_or_default(),
    }
}
