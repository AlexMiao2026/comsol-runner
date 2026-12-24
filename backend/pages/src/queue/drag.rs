//! Only the most recent accepted reorder can be dropped, and only while the queue is unchanged.

use super::actions::{ask, ids};
use super::list::{self, Entry};
use super::{Memory, Next};
use crate::shared::owner_work;
use comsolq_shared::queue::Priority;
use comsolq_shared::work::{Action, CUTOFF_WARNING, Place, WaitingOrder};
use comsolq_shared::{Answer, Request, State};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueuePreview {
    pub id: String,
    pub anchor: String,
    pub after: bool,
    pub title: String,
    pub text: String,
    pub warning: String,
    pub ready: bool,
    pub bad: bool,
}

#[derive(Debug)]
pub(super) struct Drag {
    id: String,
    anchor: String,
    after: bool,
    title: String,
    request: Request,
    result: Option<Result<(Priority, u64), String>>,
}

impl Drag {
    pub fn valid(&self, state: &State) -> bool {
        let Request::Work(work) = &self.request else { return false };
        matches!(&work.action, Action::Move { expected: Some(before), .. } if *before == WaitingOrder::of(state))
    }

    fn read(&self, answer: &Answer) -> Result<(Priority, u64), String> {
        let report = match answer {
            Answer::Report(report) if report.code == 0 => report,
            Answer::Report(report) => return Err(report.message.clone()),
            Answer::Refused { message } => return Err(message.clone()),
            _ => return Err("The move could not be checked.".into()),
        };
        let changed = Vec::<String>::deserialize(&report.data["jobs"]).map_err(|_| "No jobs were returned.")?;
        if changed.is_empty() {
            return Err("Nothing would change.".into());
        }
        let Request::Work(work) = &self.request else { unreachable!() };
        let Action::Move { jobs, priority: Some(priority), .. } = &work.action else { unreachable!() };
        let reported = Priority::deserialize(&report.data["priority"]).ok();
        if reported != Some(*priority) || changed.iter().any(|id| !jobs.contains(id)) {
            return Err("The queue changed. Move the job again.".into());
        }
        let place = report.data["place"].as_u64().filter(|n| *n > 0).ok_or("No place was returned.")?;
        Ok((*priority, place))
    }
}

fn move_row(state: &State, entry: &Entry, anchor: &Entry, after: bool) -> Action {
    let place = if after {
        Place::After(anchor.waiting.last().unwrap().id.clone())
    } else {
        Place::Before(anchor.waiting[0].id.clone())
    };
    Action::Move {
        jobs: ids(&entry.waiting),
        place,
        priority: Some(anchor.waiting[0].priority),
        expected: Some(WaitingOrder::of(state)),
        machine: None,
    }
}

impl Memory {
    pub(super) fn step(&self, state: &State, id: &str, down: bool) -> Next {
        let entries = list::open(self, state);
        let Some(at) = entries.iter().position(|e| e.id == id) else { return Next::Draw };
        let Some(next) = at.checked_add_signed(if down { 1 } else { -1 }).and_then(|i| entries.get(i)) else {
            return Next::Draw;
        };
        ask(move_row(state, &entries[at], next, down))
    }

    pub(super) fn drag_row(&mut self, state: &State, id: &str, anchor: &str, after: bool) -> Next {
        let entries = list::open(self, state);
        let entry = entries.iter().find(|e| e.id == id);
        let target = entries.iter().find(|e| e.id == anchor && e.id != id);
        let (Some(entry), Some(target)) = (entry, target) else {
            self.drag = None;
            return Next::Draw;
        };
        let request = owner_work(move_row(state, entry, target, after), true);
        if self.drag.as_ref().is_some_and(|d| d.request == request) {
            return Next::Draw;
        }
        let title = state.batches.iter().find(|b| b.id == id).map_or(&entry.jobs[0].name, |b| &b.name);
        self.drag = Some(Drag {
            id: id.into(),
            anchor: anchor.into(),
            after,
            title: title.clone(),
            request: request.clone(),
            result: None,
        });
        Next::Ask(request)
    }

    pub(super) fn preview_answer(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Work(work) = request else { return false };
        if !work.context.dry_run || !matches!(work.action, Action::Move { .. }) {
            return false;
        }
        if let Some(drag) = &mut self.drag
            && drag.request == *request
            && drag.result.is_none()
        {
            drag.result = Some(drag.read(answer));
        }
        true
    }

    pub(super) fn preview(&self) -> Option<QueuePreview> {
        let drag = self.drag.as_ref()?;
        let (text, warning, ready, bad) = match &drag.result {
            Some(Ok((priority, place))) => {
                let warning = if *priority == Priority::Cutoff { CUTOFF_WARNING } else { "" };
                (format!("{} · Place {place}", list::priority(*priority)), warning, true, false)
            }
            Some(Err(reason)) => (reason.clone(), "", false, true),
            None => ("Checking the move…".into(), "", false, false),
        };
        Some(QueuePreview {
            id: drag.id.clone(),
            anchor: drag.anchor.clone(),
            after: drag.after,
            title: drag.title.clone(),
            text,
            warning: warning.into(),
            ready,
            bad,
        })
    }

    pub(super) fn drop_preview(&mut self, state: &State) -> Next {
        let Some(drag) = self.drag.take() else { return Next::Draw };
        if !drag.valid(state) || !matches!(drag.result, Some(Ok(_))) {
            return Next::Draw;
        }
        let Request::Work(work) = drag.request else { unreachable!() };
        ask(work.action)
    }
}
