//! Browse jobs independently of the timeline's search and project filters.

use crate::shared::job::{Look, QueueField, QueueFieldKind, Row, StopPrompt, matches_run};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum JobsIntent {
    Inspect { id: String },
    Browse { finished: bool },
    Filter { filter: JobFilter },
    Find { text: String },
    Reverse,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum JobFilter {
    #[default]
    All,
    Running,
    Queued,
    Finished,
    Failed,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct JobChoice {
    pub id: String,
    pub group: String,
    pub display_id: String,
    pub name: String,
    pub about: String,
    pub hue: u8,
    pub status: String,
    pub look: Look,
    pub machine: String,
    pub priority_hue: u8,
    pub priority: Option<QueueField>,
    pub expected: String,
    pub progress: String,
    pub cores: String,
    pub picked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct JobsView {
    pub find: String,
    pub filter: JobFilter,
    pub reversed: bool,
    pub rows: Vec<JobChoice>,
    pub selected: Option<Box<Row>>,
    pub metrics: Vec<JobMetric>,
    pub stop: Option<StopPrompt>,
    pub more: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct JobMetric {
    pub title: String,
    pub value: String,
    pub context: String,
    pub priority: Option<u8>,
}

fn metrics(row: &Row) -> Vec<JobMetric> {
    let facts = row.detail.as_ref().and_then(|detail| detail.facts.as_ref());
    let metric = |title: &str, value: &str, context: &str| JobMetric {
        title: title.into(),
        value: value.into(),
        context: context.into(),
        priority: None,
    };
    let finished = matches!(row.look, Look::Done | Look::Stopped | Look::Failed);
    let interval = match row.look {
        Look::Waiting | Look::Paused => "Not started".into(),
        _ if row.started == "—" => if finished { "Did not start" } else { "Starting" }.into(),
        Look::Running => format!("{} – Now", row.started),
        _ => format!("{} – {}", row.started, row.ended),
    };
    let memory = match facts.and_then(|f| f.peak.as_ref()) {
        Some(peak) => metric("Peak RAM", peak, &format!("{} booked", row.memory)),
        None => metric(
            "Memory",
            &row.memory,
            match row.look {
                Look::Waiting | Look::Paused => "Requested",
                _ if row.memory != "—" => "Booked",
                _ => "",
            },
        ),
    };
    let progress = match facts.and_then(|f| f.solver.as_ref()) {
        Some(chart) => metric("Samples", &chart.samples, &chart.batches),
        None if row.progress.percent.is_empty() => metric("Progress", &row.status, &row.progress.text),
        None => metric("Progress", &row.progress.percent, &row.status),
    };
    let gpu = if row.gpu_text == "—" { String::new() } else { format!("GPU {}", row.gpu_text) };
    vec![
        metric(if finished { "Duration" } else { "Elapsed" }, &row.elapsed, &interval),
        metric("CPU", &row.cores, &row.machine),
        memory,
        progress,
        JobMetric { priority: Some(row.priority_hue), ..metric("Priority", &row.priority, &gpu) },
    ]
}

#[derive(Default)]
pub(crate) struct Memory {
    filter: JobFilter,
    find: String,
    reversed: bool,
}

impl Memory {
    pub(crate) fn act(&mut self, intent: JobsIntent, arriving: bool) -> Option<String> {
        match intent {
            JobsIntent::Inspect { id } => {
                if arriving {
                    self.filter = JobFilter::All;
                    self.find.clear();
                }
                return Some(id);
            }
            JobsIntent::Browse { finished } => {
                self.filter = if finished { JobFilter::Finished } else { JobFilter::All };
                self.find.clear();
            }
            JobsIntent::Find { text } => self.find = text,
            JobsIntent::Filter { filter } => self.filter = filter,
            JobsIntent::Reverse => self.reversed = !self.reversed,
        }
        None
    }

    fn accepts(&self, row: &Row) -> bool {
        let fits = match self.filter {
            JobFilter::All => true,
            JobFilter::Running => row.look == Look::Running,
            JobFilter::Queued => matches!(row.look, Look::Paused | Look::Waiting),
            JobFilter::Finished => matches!(row.look, Look::Done | Look::Stopped | Look::Failed),
            JobFilter::Failed => row.look == Look::Failed,
            JobFilter::Stopped => row.look == Look::Stopped,
        };
        if !fits || self.find.is_empty() {
            return fits;
        }
        // Match the number by whole fields, so a task 1 search does not also return task 10.
        let about = row.experiment_id().and_then(|id| row.about.strip_prefix(id)).unwrap_or(&row.about);
        let mut text = [about, &row.name, &row.machine, &row.priority, &row.status].join(" ");
        for param in &row.params {
            text.extend([" ", &param.name, " ", &param.value]);
        }
        matches_run(&self.find, &text, row.experiment_id())
    }

    pub(crate) fn view(&self, mut jobs: Vec<Row>, more: String, stop: Option<StopPrompt>) -> JobsView {
        if self.reversed {
            jobs.reverse();
        }
        let mut selected = None;
        let mut rows = vec![];
        let mut previous = String::new();
        for row in jobs.into_iter().filter(|r| self.accepts(r)) {
            let picked = row.detail.is_some();
            rows.push(JobChoice {
                id: row.id.clone(),
                group: row.heading(&mut previous),
                display_id: row.display_id.clone(),
                name: row.name.clone(),
                about: row.about.clone(),
                hue: row.hue,
                look: row.look,
                status: row.status.clone(),
                machine: row.machine.clone(),
                priority_hue: row.priority_hue,
                priority: row.controls.fields.iter().find(|f| f.kind == QueueFieldKind::Priority).cloned(),
                expected: row.controls.expected.clone(),
                progress: if row.progress.percent.is_empty() {
                    row.elapsed.clone()
                } else {
                    row.progress.percent.clone()
                },
                cores: row.cores.clone(),
                picked,
            });
            if picked {
                let mut row = row;
                if let Some(detail) = &mut row.detail
                    && detail.controls.target == row.controls.target
                    && detail.controls.fields.is_empty()
                {
                    detail.controls.fields.clone_from(&row.controls.fields);
                }
                selected = Some(Box::new(row));
            }
        }
        let metrics = selected.as_deref().map(metrics).unwrap_or_default();
        JobsView {
            find: self.find.clone(),
            filter: self.filter,
            reversed: self.reversed,
            rows,
            selected,
            metrics,
            stop,
            more,
        }
    }
}
