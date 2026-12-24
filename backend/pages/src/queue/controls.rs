//! The same actions and choices apply to a row, one run in it, or the ticked rows.

use super::Memory;
use super::list::{priority, priority_hue};
use comsolq_shared::queue::{Gpu, Job, JobState, Priority};
use comsolq_shared::{State, words};
use serde::{Deserialize, Serialize};

const CORES: [u32; 10] = [1, 2, 4, 8, 12, 16, 24, 32, 48, 64];
const MEMORY: [u32; 11] = [4, 8, 16, 24, 32, 48, 64, 96, 128, 192, 256];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueCheck {
    pub checked: bool,
    pub mixed: bool,
}

impl QueueCheck {
    pub(super) fn from(values: impl Iterator<Item = bool>) -> Option<Self> {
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
    pub fields: Vec<QueueField>,
    pub keep: Option<QueueCheck>,
    pub buttons: Vec<QueueButton>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueField {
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

pub(super) enum Location {
    Row,
    Detail,
    Run,
    Bulk,
}

impl Memory {
    pub(super) fn bulk(&self, state: &State) -> Option<QueueBulk> {
        if self.ticked.is_empty() {
            return None;
        }
        let jobs = self.selected(state, None);
        let mut text = format!("{} ticked", self.ticked.len());
        if jobs.len() > self.ticked.len() {
            text.push_str(&format!(", {} runs", jobs.len()));
        }
        Some(QueueBulk { text, controls: view(state, &jobs, None, Location::Bulk) })
    }
}

pub(super) fn view(state: &State, jobs: &[&Job], target: Option<&str>, location: Location) -> QueueControls {
    use QueueCommand::*;
    let mut view = QueueControls { target: target.map(str::to_owned), ..Default::default() };
    let row = matches!(location, Location::Row);
    let waiting: Vec<_> = jobs.iter().copied().filter(|j| j.is_waiting()).collect();
    let mut button = |label: &str, command| {
        view.buttons.push(QueueButton { label: label.into(), command, danger: command == Stop });
    };
    if !waiting.is_empty() {
        if !matches!(location, Location::Detail) {
            view.fields.push(machines(state, &waiting));
            view.fields.push(numbers(state, &waiting, true));
            view.fields.push(priorities(&waiting));
        }
        if !row {
            view.fields.push(numbers(state, &waiting, false));
            let capable: Vec<_> = waiting.iter().copied().filter(|job| job.can_use_gpu).collect();
            if !capable.is_empty() {
                view.fields.push(gpu(&capable, capable.len() != waiting.len()));
            }
            if waiting.iter().any(|j| !j.paused) {
                button("Start next", StartNext);
                button("Pause", Pause);
            }
            if waiting.iter().any(|j| j.paused) {
                button("Resume", Resume);
            }
        }
    }
    if !row {
        view.keep = QueueCheck::from(jobs.iter().filter(|j| !j.is_ended()).filter_map(|j| j.keep_model));
    }
    let running = jobs.iter().filter(|j| j.state == JobState::Running).count();
    if running > 0 {
        button(if running + waiting.len() > 1 { "Stop all…" } else { "Stop…" }, Stop);
    } else if !waiting.is_empty() {
        button(if waiting.len() > 1 { "Remove all" } else { "Remove" }, Remove);
    } else if !jobs.is_empty() && jobs.iter().all(|j| j.is_ended()) {
        button("Run again", Again);
    }
    view
}

fn common<T: PartialEq>(jobs: &[&Job], read: impl Fn(&Job) -> T) -> Option<T> {
    let value = read(jobs.first()?);
    jobs.iter().skip(1).all(|job| read(job) == value).then_some(value)
}

fn field(
    kind: QueueFieldKind,
    label: &str,
    selected: Option<QueueEdit>,
    items: impl IntoIterator<Item = (String, QueueEdit, Option<u8>)>,
) -> QueueField {
    let mut options = Vec::new();
    if selected.is_none() {
        let hue = (kind == QueueFieldKind::Priority).then(|| priority_hue(None));
        options.push(QueueOption { name: "Different".into(), picked: true, hue, edit: None });
    }
    options.extend(items.into_iter().map(|(name, edit, hue)| QueueOption {
        picked: selected.as_ref() == Some(&edit),
        name,
        hue,
        edit: Some(edit),
    }));
    QueueField { kind, label: label.into(), options }
}

fn machines(state: &State, jobs: &[&Job]) -> QueueField {
    let chosen = common(jobs, |j| j.set.machine.clone());
    let mut options = vec![("Any computer".into(), QueueEdit::Machine { id: None }, None)];
    options
        .extend(state.machines.iter().map(|m| (m.name.clone(), QueueEdit::Machine { id: Some(m.id.clone()) }, None)));
    if let Some(Some(id)) = &chosen
        && state.machine(id).is_none()
    {
        options.push((id.clone(), QueueEdit::Machine { id: Some(id.clone()) }, None));
    }
    field(QueueFieldKind::Machine, "Computer", chosen.map(|id| QueueEdit::Machine { id }), options)
}

fn numbers(state: &State, jobs: &[&Job], cores: bool) -> QueueField {
    let (kind, label, steps) = if cores {
        (QueueFieldKind::Cores, "Cores", CORES.as_slice())
    } else {
        (QueueFieldKind::Memory, "Memory", MEMORY.as_slice())
    };
    let most = state.machines.iter().map(|m| if cores { m.core_limit } else { m.memory_limit }).max().unwrap_or(0);
    let chosen = common(jobs, |j| if cores { j.set.cores } else { j.set.memory });
    let edit = |n| if cores { QueueEdit::Cores { count: n } } else { QueueEdit::Memory { gb: n } };
    let text = |n| if cores { words::plural(n, "core") } else { format!("{n} GB") };
    let mut options = vec![("Auto".into(), edit(None), None)];
    // Include a nonstandard value set by command, also after a machine limit changed.
    let mut values: Vec<_> = steps.iter().copied().filter(|n| *n <= most).chain(chosen.flatten()).collect();
    values.extend((most > 0).then_some(most));
    values.sort_unstable();
    values.dedup();
    options.extend(values.into_iter().map(|n| (text(n), edit(Some(n)), None)));
    field(kind, label, chosen.map(edit), options)
}

fn priorities(jobs: &[&Job]) -> QueueField {
    let edit = |p| match p {
        Priority::Cutoff => QueueEdit::Cutoff,
        Priority::High => QueueEdit::High,
        Priority::Medium => QueueEdit::Medium,
        Priority::Low => QueueEdit::Low,
    };
    field(
        QueueFieldKind::Priority,
        "Priority",
        common(jobs, |j| edit(j.priority)),
        [Priority::Cutoff, Priority::High, Priority::Medium, Priority::Low]
            .map(|p| (priority(p).into(), edit(p), Some(priority_hue(Some(p))))),
    )
}

fn gpu(jobs: &[&Job], subset: bool) -> QueueField {
    let edit = |gpu: Option<Gpu>| QueueEdit::Gpu { on: gpu.map(|gpu| gpu == Gpu::On) };
    field(
        QueueFieldKind::Gpu,
        if subset { "GPU for supported runs" } else { "GPU" },
        common(jobs, |j| edit(j.set.gpu)),
        [
            ("Auto".into(), edit(None), None),
            ("Only with it".into(), edit(Some(Gpu::On)), None),
            ("Without it".into(), edit(Some(Gpu::Off)), None),
        ],
    )
}
