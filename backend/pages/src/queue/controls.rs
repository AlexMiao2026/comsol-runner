//! The same actions and choices apply to a row, one run in it, or the ticked rows.

use super::Memory;
use super::list::{Data, priority, priority_hue};
use comsolq_shared::queue::{Gpu, Job, JobState, Priority};
use comsolq_shared::work::EditState;
use comsolq_shared::{State, words};

const CORES: [u32; 15] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 24, 32, 48, 64];
const MEMORY: [u32; 11] = [4, 8, 16, 24, 32, 48, 64, 96, 128, 192, 256];

use crate::shared::job::*;

pub(super) enum Location {
    Row,
    Detail,
    Run,
    Bulk,
}

impl Memory {
    pub(super) fn bulk(&self, data: &Data) -> Option<QueueBulk> {
        if self.ticked.is_empty() {
            return None;
        }
        let jobs = self.selected(data.state, None);
        let mut text = format!("{} ticked", self.ticked.len());
        if jobs.len() > self.ticked.len() {
            text.push_str(&format!(", {} runs", jobs.len()));
        }
        Some(QueueBulk { text, controls: view(data, &jobs, None, Location::Bulk) })
    }
}

pub(super) fn view(data: &Data, jobs: &[&Job], target: Option<&str>, location: Location) -> QueueControls {
    use QueueCommand::*;
    let mut view = QueueControls { target: target.map(str::to_owned), ..Default::default() };
    let row = matches!(location, Location::Row);
    let waiting: Vec<_> = jobs.iter().copied().filter(|j| j.is_waiting()).collect();
    let mut button = |label: &str, command| {
        view.buttons.push(QueueButton { label: label.into(), command, danger: command == Stop });
    };
    if !waiting.is_empty() {
        if !matches!(location, Location::Detail) {
            view.fields.push(machines(data.state, &waiting));
            view.fields.push(numbers(data, &waiting, true, row));
            view.fields.push(numbers(data, &waiting, false, row));
            let capable: Vec<_> = waiting.iter().copied().filter(|job| job.can_use_gpu).collect();
            if !capable.is_empty() {
                view.fields.push(gpu(&capable, capable.len() != waiting.len()));
            }
            view.fields.push(priorities(&waiting));
        }
        if !row {
            if waiting.iter().any(|j| !j.paused) {
                button("Start next", StartNext);
                button("Pause", Pause);
            }
            if waiting.iter().any(|j| j.paused) {
                button("Resume", Resume);
            }
        }
    }
    // An active run can change only its own model choice, never that of a waiting group.
    let editable = jobs.iter().copied().filter(|j| j.is_waiting() || (!row && target == Some(&j.id) && j.is_active()));
    if !row {
        view.keep = QueueCheck::from(editable.clone().filter_map(|j| j.keep_model));
    }
    if !waiting.is_empty() || view.keep.is_some() {
        let expected: Vec<_> = editable.map(EditState::of).collect();
        view.expected = serde_json::to_string(&expected).expect("Edit settings contain only JSON values");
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
    let hint = if kind == QueueFieldKind::Priority { comsolq_shared::work::CUTOFF_WARNING } else { "" };
    QueueField { kind, hint: hint.into(), label: label.into(), options }
}

fn machines(state: &State, jobs: &[&Job]) -> QueueField {
    let chosen = common(jobs, |j| j.set.machine.clone());
    let mut options = vec![("Any".into(), QueueEdit::Machine { id: None }, None)];
    options
        .extend(state.machines.iter().map(|m| (m.name.clone(), QueueEdit::Machine { id: Some(m.id.clone()) }, None)));
    if let Some(Some(id)) = &chosen
        && state.machine(id).is_none()
    {
        options.push((id.clone(), QueueEdit::Machine { id: Some(id.clone()) }, None));
    }
    field(QueueFieldKind::Machine, "Platform", chosen.map(|id| QueueEdit::Machine { id }), options)
}

fn numbers(data: &Data, jobs: &[&Job], cores: bool, compact: bool) -> QueueField {
    let state = data.state;
    let (kind, label, steps) = if cores {
        (QueueFieldKind::Cores, "CPU cores", CORES.as_slice())
    } else {
        (QueueFieldKind::Memory, "Memory", MEMORY.as_slice())
    };
    let most = state.machines.iter().map(|m| if cores { m.core_limit } else { m.memory_limit }).max().unwrap_or(0);
    let chosen = common(jobs, |j| if cores { j.set.cores } else { j.set.memory });
    let edit = |n| if cores { QueueEdit::Cores { count: n } } else { QueueEdit::Memory { gb: n } };
    let text = |n: u32| match (cores, compact) {
        (false, _) => format!("{n} GB"),
        (true, false) => words::plural(n, "core"),
        (true, true) => n.to_string(),
    };
    let suggested = common(jobs, |job| {
        data.candidates.get(job.id.as_str()).map(|next| if cores { next.cores } else { next.memory })
    })
    .flatten();
    let auto =
        suggested.filter(|_| chosen == Some(None)).map_or_else(|| "Auto".into(), |n| format!("Auto ~{}", text(n)));
    let mut options = vec![(auto, edit(None), None)];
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
            ("On".into(), edit(Some(Gpu::On)), None),
            ("Off".into(), edit(Some(Gpu::Off)), None),
        ],
    )
}
