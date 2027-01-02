//! One description of a job for the queue, the inspector and the command.

use super::{Fact, Remark, System};
use serde::{Deserialize, Serialize};

mod solver;
pub use solver::{SolverChart, SolverPoint};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct StopPrompt {
    pub title: String,
    pub text: String,
    pub label: String,
    pub can_keep: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueCheck {
    pub checked: bool,
    pub mixed: bool,
}

impl QueueCheck {
    pub(crate) fn from(values: impl Iterator<Item = bool>) -> Option<Self> {
        let mut values = values.peekable();
        let first = *values.peek()?;
        let mixed = values.any(|v| v != first);
        Some(Self { checked: first && !mixed, mixed })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueBulk {
    pub text: String,
    pub controls: QueueControls,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueControls {
    /// Job, batch or run number. None for all ticked entries.
    pub target: Option<String>,
    // The window returns this snapshot unchanged, even if another view has arrived.
    pub expected: String,
    pub fields: Vec<QueueField>,
    pub group: Option<u32>,
    pub keep: Option<QueueCheck>,
    pub buttons: Vec<QueueButton>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueField {
    pub hint: String,
    pub kind: QueueFieldKind,
    pub label: String,
    pub options: Vec<QueueOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum QueueFieldKind {
    Machine,
    Cores,
    Priority,
    Memory,
    Gpu,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueOption {
    pub name: String,
    pub picked: bool,
    pub hue: Option<u8>,
    /// None for the placeholder when the jobs have different settings.
    pub edit: Option<QueueEdit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum QueueEdit {
    Machine { id: Option<String> },
    Cores { count: Option<u32> },
    Memory { gb: Option<u32> },
    Gpu { on: Option<bool> },
    Cutoff,
    High,
    Medium,
    Low,
    Keep { keep: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueButton {
    pub label: String,
    pub command: QueueCommand,
    pub danger: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum QueueCommand {
    StartNext,
    Pause,
    Resume,
    Stop,
    Remove,
    Again,
}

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
    pub peak: Option<String>,
    pub solver: Option<SolverChart>,
    /// Empty: nothing yet.
    pub log: String,
    pub events: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Row {
    /// The number of the job or batch.
    pub id: String,
    /// The experiment label, or the original job number for unnumbered work.
    pub display_id: String,
    /// Empty for legacy jobs. Shared by all devices and attempts of one experiment.
    pub experiment_group: String,
    pub project: String,
    pub runtime: String,
    pub name: String,
    pub subtitle: String,
    /// Tooltip with the job number, files, project and agent.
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
    /// Absent when the target is open or the platform is unknown.
    pub system: Option<System>,
    /// Progress comes from the last report of an offline computer.
    pub last_seen: bool,
    pub cores: String,
    pub memory: String,
    pub gpu_text: String,
    pub started: String,
    pub ended: String,
    pub elapsed: String,
    pub time_hint: String,
    pub status: String,
    pub next_up: String,
    pub next_hint: String,
    /// The previous visible waiting row has a different priority.
    pub boundary: bool,
    pub priority: String,
    pub priority_hue: u8,
    pub progress: Progress,
    /// A compact summary under the open row on Queen.
    pub preview: Vec<Fact>,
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

/// How a job looks. A job that is stopping looks like a running one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Look {
    Running,
    Waiting,
    Paused,
    Done,
    Failed,
    Stopped,
}

use comsolq_shared::{State, experiment::Experiment, queue::Job};

pub(crate) fn experiment_group(experiment: Option<&Experiment>) -> String {
    let Some(e) = experiment else { return String::new() };
    [Some(e.id.as_str()), e.task_key.as_deref(), e.parameter_key.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) fn matches_run(search: &str, text: &str, experiment: Option<&str>) -> bool {
    let text = text.to_lowercase();
    search.to_lowercase().split_whitespace().all(|word| {
        text.contains(word) || experiment.is_some_and(|id| comsolq_shared::experiment::matches_display(id, word))
    })
}

impl Row {
    /// Choose the heading after filtering, so hiding one device cannot hide the group title.
    pub(crate) fn heading(&self, previous: &mut String) -> String {
        if *previous == self.experiment_group {
            return String::new();
        }
        previous.clone_from(&self.experiment_group);
        previous.clone()
    }

    pub(crate) fn experiment_id(&self) -> Option<&str> {
        (!self.experiment_group.is_empty()).then_some(&self.display_id)
    }
}

/// An offline job is still on the queue, but only its last report is confirmed.
pub(crate) fn last_seen(state: &State, job: &Job) -> Option<f64> {
    if !job.is_active() {
        return None;
    }
    let machine = state.machine(job.machine.as_deref()?)?;
    (!machine.online).then(|| machine.last_seen.min(state.now))
}
