//! Edits carry their original selection. A waiting removal can never become a confirmed stop on a redraw.

use super::{Memory, QueueCheck, QueueCommand, QueueEdit, Row, list, timeline};
use crate::shared::{Next, owner_work};
use comsolq_shared::queue::{Gpu, Job, JobState, Priority};
use comsolq_shared::work::{Action, Changes, Choice, EditState, Place};
use comsolq_shared::{State, words};
use std::collections::HashSet;

use super::StopPrompt;

#[derive(Debug)]
pub(super) struct PendingStop {
    pub prompt: StopPrompt,
    jobs: Vec<(String, JobState)>,
}

impl PendingStop {
    fn new(state: &State, jobs: &[&Job]) -> Option<Self> {
        let running: Vec<_> = jobs.iter().filter(|j| j.state == JobState::Running).collect();
        let first = running.first()?;
        let waiting = jobs.len() - running.len();
        let title =
            if jobs.len() == 1 { format!("Stop {}?", first.name) } else { format!("Stop {} runs?", jobs.len()) };
        let mut text = match (running.len(), first.start) {
            (1, Some(start)) => {
                format!("{} has run for {} and is at {}%.", first.id, words::span(state.now - start), first.percent)
            }
            (1, None) => format!("{} is running.", first.id),
            (n, _) => format!("{n} are running."),
        };
        match waiting {
            0 => {}
            1 => text.push_str(" One waiting run will leave the queue."),
            n => text.push_str(&format!(" {n} waiting runs will leave the queue.")),
        }
        let mut agents = Vec::new();
        for job in jobs {
            if !agents.contains(&job.agent.as_str()) {
                agents.push(job.agent.as_str());
            }
        }
        let label = format!("Tell {} why", agents.join(" and "));
        Some(Self {
            prompt: StopPrompt { title, text, label, can_keep: running.iter().all(|job| !job.is_python()) },
            jobs: jobs.iter().map(|job| (job.id.clone(), job.state)).collect(),
        })
    }

    fn valid(&self, state: &State) -> bool {
        self.jobs.iter().all(|(id, status)| state.jobs.iter().any(|j| &j.id == id && j.state == *status))
    }
}

pub(super) fn ask(action: Action) -> Next {
    Next::Ask(owner_work(action, false))
}

pub(super) fn ids(jobs: &[&Job]) -> Vec<String> {
    jobs.iter().map(|job| job.id.clone()).collect()
}

impl Memory {
    pub(super) fn reconcile(&mut self, state: &State) {
        if !self.ticked.is_empty() {
            let live: HashSet<_> = list::waiting_entries(state).into_iter().map(|entry| entry.id).collect();
            self.ticked.retain(|id| live.contains(id.as_str()));
        }
        if self.stop.as_ref().is_some_and(|stop| !stop.valid(state)) {
            self.stop = None;
        }
        if let Some(id) = self.selected_id().and_then(timeline::local_id)
            && self.jobs(state).any(|job| job.id == id)
        {
            self.open(id.to_owned(), state);
        } else if let Some(id) = self.selected_id()
            && !self.jobs(state).any(|job| job.id == id)
            && let Some(run) = self.timeline.records(state).iter().find(|r| r.source.is_empty() && r.id == id)
        {
            self.open = Some(timeline::job_key(run));
            self.run = None;
        }
        if self.run.as_ref().is_some_and(|id| !self.jobs(state).any(|j| &j.id == id && self.open == j.batch)) {
            self.run = None;
        }
        if self.drag.as_ref().is_some_and(|drag| !drag.valid(state)) {
            self.drag = None;
        }
    }

    pub(super) fn tick(&mut self, state: &State, id: String, ticked: bool) {
        if !ticked {
            self.ticked.remove(&id);
        } else if list::waiting_entries(state).iter().any(|entry| entry.id == id) {
            self.ticked.insert(id);
        }
    }

    pub(super) fn tick_all(&mut self, state: &State, ticked: bool) {
        if ticked && self.queued_collapsed {
            return;
        }
        self.ticked.clear();
        if ticked {
            self.ticked = list::open(self, state).into_iter().map(|entry| entry.id.to_owned()).collect();
        }
    }

    pub(super) fn check_all(&self, rows: &[Row]) -> Option<QueueCheck> {
        let mut check = QueueCheck::from(rows.iter().filter_map(|r| r.ticked))?;
        check.mixed |= !self.ticked.is_empty() && !check.checked;
        Some(check)
    }

    pub(super) fn selected<'a>(&'a self, state: &'a State, target: Option<&str>) -> Vec<&'a Job> {
        // A held restart or a differently targeted sibling can have a row of its own.
        let Some(id) = target else {
            return list::waiting_entries(state)
                .into_iter()
                .filter(|entry| self.ticked.contains(entry.id))
                .flat_map(|entry| entry.jobs)
                .collect();
        };
        if let Some(job) = self.jobs(state).find(|job| job.id == id) {
            return vec![job];
        }
        let mut jobs: Vec<_> = self.jobs(state).filter(|job| job.submission() == id).collect();
        if jobs.iter().any(|job| job.is_waiting()) {
            let group = list::waiting_entries(state).into_iter().find(|entry| entry.id == id);
            jobs.retain(|job| !job.is_waiting() || group.is_some() && job.restart_after.is_none());
        }
        jobs
    }

    pub(super) fn edit(snapshot: &str, value: QueueEdit) -> Next {
        let invalid = || Next::Refuse("Cannot check this edit. Review the jobs and try again.".into());
        let Ok(mut expected) = serde_json::from_str::<Vec<EditState>>(snapshot) else { return invalid() };
        // The GPU and model choices can apply to only part of the original selection.
        expected.retain(|j| match &value {
            QueueEdit::Keep { .. } => j.keep_model.is_some(),
            QueueEdit::Gpu { .. } => j.can_use_gpu,
            _ => true,
        });
        if expected.is_empty() {
            return invalid();
        }
        let mut change = Changes::default();
        match value {
            QueueEdit::Machine { id } => change.machine = Some(choice(id)),
            QueueEdit::Cores { count } => change.cores = Some(choice(count)),
            QueueEdit::Memory { gb } => change.memory = Some(choice(gb)),
            QueueEdit::Gpu { on } => change.gpu = Some(choice(on.map(|on| if on { Gpu::On } else { Gpu::Off }))),
            QueueEdit::Cutoff => change.priority = Some(Priority::Cutoff),
            QueueEdit::High => change.priority = Some(Priority::High),
            QueueEdit::Medium => change.priority = Some(Priority::Medium),
            QueueEdit::Low => change.priority = Some(Priority::Low),
            QueueEdit::Keep { keep } => change.keep_model = Some(keep),
        }
        ask(Action::GuardedSet { expected, change })
    }

    pub(super) fn command(&mut self, state: &State, target: Option<&str>, command: QueueCommand) -> Next {
        use QueueCommand::*;
        let mut jobs = self.selected(state, target);
        if command == Again {
            return if !jobs.is_empty() && jobs.iter().all(|j| j.is_ended()) {
                ask(Action::Again { jobs: ids(&jobs), change: Changes::default() })
            } else {
                Next::Draw
            };
        }
        // A waiting row can share its submission with running siblings above it.
        jobs.retain(|j| j.is_waiting() || (j.state == JobState::Running && (command == Stop || target == Some(&j.id))));
        if command == Stop {
            self.stop = PendingStop::new(state, &jobs);
            return Next::Draw;
        }
        if command == Remove && jobs.iter().any(|j| !j.is_waiting()) {
            return Next::Draw;
        }
        jobs.retain(|j| {
            j.is_waiting()
                && match command {
                    StartNext | Pause => !j.paused,
                    Resume => j.paused,
                    _ => true,
                }
        });
        if jobs.is_empty() {
            return Next::Draw;
        }
        let jobs = ids(&jobs);
        match command {
            StartNext => ask(Action::Move { jobs, place: Place::First, priority: None, expected: None, machine: None }),
            Pause | Resume => ask(Action::Pause { jobs, paused: command == Pause }),
            Remove => ask(Action::Stop { jobs, mine: false, waiting_only: true, keep: true, note: None }),
            Again | Stop => unreachable!(),
        }
    }

    pub(super) fn confirm(&mut self, state: &State, keep: bool, note: String) -> Next {
        let Some(stop) = self.stop.take().filter(|stop| stop.valid(state)) else { return Next::Draw };
        if keep && !stop.prompt.can_keep {
            return Next::Refuse("This run cannot keep solved steps.".into());
        }
        let jobs = stop.jobs.into_iter().map(|(id, _)| id).collect();
        let note = note.trim();
        let note = (!note.is_empty()).then(|| note.chars().take(200).collect());
        ask(Action::Stop { jobs, mine: false, waiting_only: false, keep, note })
    }
}

fn choice<T>(value: Option<T>) -> Choice<T> {
    value.map_or(Choice::Auto, Choice::Fixed)
}
