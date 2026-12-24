//! The page Queue: actual runs on the time axis and the jobs still waiting.

mod actions;
mod controls;
mod detail;
mod drag;
mod finished;
mod list;
mod reports;
mod schedule;
#[cfg(test)]
mod tests;
mod timeline;

pub use actions::StopPrompt;
pub use controls::{
    QueueBulk, QueueButton, QueueCheck, QueueCommand, QueueControls, QueueEdit, QueueField, QueueFieldKind, QueueOption,
};
pub use detail::{Detail, Facts, Runs, Tile};
pub use drag::QueuePreview;
pub use list::{Param, Part, Progress, Row};
pub use schedule::{Clip, Lane, Mark, Schedule, SlotMark};
pub use timeline::{RunCard, RunTimeline, RunTrack};

use crate::PageName;
use crate::shared::{Choice, Next, matches};
use comsolq_shared::queue::{self, Job, JobState, RunRecord};
use comsolq_shared::{Answer, Request, State};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Five task colours, followed by neutral grey.
const HUES: usize = 5;
/// Minutes on the time axis. Zero fits all started runs.
pub const SPANS: [(u32, &str); 6] =
    [(1, "1 min"), (5, "5 min"), (30, "30 min"), (120, "2 h"), (480, "8 h"), (0, "All")];

/// What the window remembers of this page.
#[derive(Debug, Default)]
pub struct Memory {
    /// The job or batch whose details are shown, and the run picked in it.
    open: Option<String>,
    run: Option<String>,
    look: Option<Look>,
    project: Option<String>,
    find: String,
    all_ended: bool,
    axis: schedule::Axis,
    ticked: HashSet<String>,
    stop: Option<actions::PendingStop>,
    drag: Option<drag::Drag>,
    reports: reports::Reports,
    timeline: timeline::Pages,
}

/// What the owner does on this page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum QueueIntent {
    /// Show only what is in this state, or everything again. The next one does the same for a project.
    Look {
        look: Look,
    },
    Project {
        name: String,
    },
    Find {
        text: String,
    },
    /// Minutes on the time axis, 0 for all.
    Span {
        minutes: u32,
    },
    Pan {
        forward: bool,
    },
    Live,
    /// Zoom in around a fraction of the time axis.
    Focus {
        at: f64,
    },
    /// Halve or double the visible duration around a fraction of the time axis.
    Zoom {
        at: f64,
        inward: bool,
    },
    /// The schedule has got this many pixels for its time axis.
    Width {
        pixels: f64,
    },
    /// Open a job, a batch or one run of a batch. The same one again closes it.
    Open {
        id: String,
    },
    /// Pick a run in the open batch, or none again.
    Pick {
        run: String,
    },
    AllEnded,
    OlderRuns,
    RefreshLog,
    Tick {
        id: String,
        ticked: bool,
    },
    TickAll {
        ticked: bool,
    },
    /// A missing target means all ticked entries.
    Edit {
        target: Option<String>,
        value: QueueEdit,
    },
    Command {
        target: Option<String>,
        command: QueueCommand,
    },
    ConfirmStop {
        keep: bool,
        note: String,
    },
    CancelStop,
    Step {
        id: String,
        down: bool,
    },
    DragRow {
        id: String,
        anchor: String,
        after: bool,
    },
    Drop,
    CancelDrag,
    /// The whole queue.
    Pause {
        paused: bool,
    },
    Files {
        job: String,
    },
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

impl Look {
    fn of(job: &Job) -> Self {
        if job.is_waiting() && job.paused { Self::Paused } else { Self::from_state(job.state) }
    }

    fn from_state(state: JobState) -> Self {
        match state {
            JobState::Waiting => Self::Waiting,
            JobState::Running | JobState::Stopping => Self::Running,
            JobState::Done => Self::Done,
            JobState::Failed => Self::Failed,
            JobState::Stopped => Self::Stopped,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct QueueView {
    pub counts: Vec<Count>,
    /// Whether new starts are paused.
    pub finish: String,
    pub paused: bool,
    pub spans: Vec<Span>,
    pub timeline: RunTimeline,
    pub schedule: Schedule,
    pub projects: Vec<Project>,
    pub find: String,
    /// A running job opened from the chart.
    pub selected: Option<Box<Row>>,
    pub waiting_title: String,
    pub rows: Vec<Row>,
    pub finished_title: String,
    pub finished: Vec<Row>,
    pub tick_all: Option<QueueCheck>,
    pub bulk: Option<Box<QueueBulk>>,
    pub stop: Option<StopPrompt>,
    pub preview: Option<QueuePreview>,
    /// What the button for more ended jobs says. Empty: there are no more.
    pub more: String,
    /// Why the list is empty, if it is.
    pub nothing: String,
}

/// How many jobs are in a state. A click shows only those.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Count {
    pub look: Look,
    #[cfg_attr(feature = "typescript", ts(type = "number"))]
    pub jobs: u64,
    pub word: String,
    pub picked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Span {
    pub minutes: u32,
    pub choice: Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Project {
    pub hue: u8,
    pub choice: Choice,
}

impl Memory {
    pub fn act(&mut self, intent: QueueIntent, state: &State) -> Next {
        use QueueIntent::*;
        if !matches!(intent, DragRow { .. } | Drop | Width { .. }) {
            self.drag = None;
        }
        match intent {
            Look { look } => self.look = toggled(&self.look, look),
            Project { name } => self.project = toggled(&self.project, name),
            Find { text } => self.find = text,
            Span { minutes } => self.axis.span(minutes),
            Pan { forward } => self.axis.pan(forward),
            Live => self.axis.span(5),
            Focus { at } => self.axis.focus(at),
            Zoom { at, inward } => self.axis.zoom(at, inward),
            Width { pixels } => self.axis.width(pixels),
            Open { id } => {
                self.open(id, state);
                return self.show_log(state, true);
            }
            Pick { run } => {
                if self.jobs(state).any(|j| j.id == run && j.batch.is_some() && j.batch == self.open) {
                    self.run = toggled(&self.run, run);
                    return self.show_log(state, true);
                }
            }
            AllEnded => return self.history(),
            OlderRuns => return self.timeline.older(state),
            RefreshLog => return self.show_log(state, true),
            Tick { id, ticked } => self.tick(state, id, ticked),
            TickAll { ticked } => self.tick_all(state, ticked),
            Edit { target, value } => return self.edit(state, target.as_deref(), value),
            Command { target, command } => return self.command(state, target.as_deref(), command),
            ConfirmStop { keep, note } => return self.confirm(state, keep, note),
            CancelStop => self.stop = None,
            Step { id, down } => return self.step(state, &id, down),
            DragRow { id, anchor, after } => return self.drag_row(state, &id, &anchor, after),
            Drop => return self.drop_preview(state),
            CancelDrag => {}
            Pause { paused } => return Next::Ask(queue::Request::Pause { paused }.into()),
            Files { job } => {
                let folder = self.jobs(state).find(|j| j.id == job).map(|j| j.submission().to_owned());
                if queue::valid_id(&job) {
                    return Next::Show(PageName::Files, folder.unwrap_or(job));
                }
            }
        }
        if self.reports.filters_changed(self) {
            self.reports.clear_history();
        }
        Next::Draw
    }

    pub(crate) fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        self.preview_answer(request, answer)
            || self.reports.answered(request, answer)
            || self.timeline.answered(request, answer)
    }

    pub(crate) fn refresh(&mut self, state: &State) -> Next {
        self.timeline.refresh(state);
        let log = self.show_log(state, false);
        if log != Next::Draw {
            return log;
        }
        let page = self.timeline.preload(state);
        if page != Next::Draw {
            return page;
        }
        self.reports.load_local(state, self.timeline.records(state))
    }

    fn open(&mut self, id: String, state: &State) {
        let batch = self.jobs(state).find(|j| j.id == id).and_then(|j| j.batch.clone());
        let wanted = match batch {
            Some(batch) => (Some(batch), Some(id)),
            None => (Some(id), None),
        };
        let same = self.open == wanted.0 && self.run == wanted.1;
        (self.open, self.run) = if same { (None, None) } else { wanted };
    }

    fn selected_id(&self) -> Option<&str> {
        self.run.as_deref().or(self.open.as_deref())
    }

    fn matches_job(&self, job: &Job) -> bool {
        list::matches_jobs(self, &[job])
    }

    fn matches_record(&self, run: &RunRecord) -> bool {
        self.look.is_none_or(|look| Look::from_state(run.state) == look)
            && self.project.as_ref().is_none_or(|project| *project == run.project)
            && (self.find.is_empty()
                || matches(&self.find, &[&*run.source, &run.id, &run.name, &run.project, &run.machine_name].join(" ")))
    }

    pub fn view(&mut self, state: &State) -> QueueView {
        self.project_view(state, false)
    }

    /// Commands can list whole submissions, including running and ended jobs.
    pub fn list(&mut self, state: &State) -> QueueView {
        self.project_view(state, true)
    }

    fn project_view(&mut self, state: &State, all_jobs: bool) -> QueueView {
        self.timeline.refresh(state);
        self.reconcile(state);
        let list = if all_jobs { list::all(self, state) } else { list::waiting(self, state) };
        let finished = if all_jobs { Vec::new() } else { finished::rows(self, state) };
        let waiting = list
            .rows
            .iter()
            .flat_map(|r| &r.progress.parts)
            .filter(|part| matches!(part.look, Look::Waiting | Look::Paused))
            .map(|part| part.runs)
            .sum::<u32>();
        let mut projects = state.projects.clone();
        if !all_jobs {
            let mut seen: HashSet<_> = state.projects.iter().collect();
            for run in self.timeline.records(state) {
                if seen.insert(&run.project) {
                    projects.push(run.project.clone());
                }
            }
        }
        QueueView {
            counts: self.counts(state, all_jobs),
            finish: if state.paused { "Paused, nothing new starts".into() } else { String::new() },
            paused: state.paused,
            spans: SPANS
                .map(|(minutes, name)| Span {
                    minutes,
                    choice: Choice { name: name.into(), picked: self.axis.picked(minutes) },
                })
                .into(),
            timeline: self.timeline.view(state),
            schedule: schedule::view(self, state),
            projects: projects
                .iter()
                .map(|project| Project {
                    hue: project_hue(state, project),
                    choice: Choice { name: project.clone(), picked: self.project.as_ref() == Some(project) },
                })
                .collect(),
            find: self.find.clone(),
            tick_all: self.check_all(&list.rows),
            bulk: self.bulk(state).map(Box::new),
            stop: self.stop.as_ref().map(|stop| stop.prompt.clone()),
            preview: self.preview(),
            selected: if all_jobs { None } else { list::selected(self, state).map(Box::new) },
            waiting_title: format!("Waiting · {waiting}"),
            rows: list.rows,
            finished_title: format!("Ended · {}", finished.len()),
            finished,
            more: list.more,
            nothing: list.nothing,
        }
    }

    fn counts(&self, state: &State, all_jobs: bool) -> Vec<Count> {
        let total = |look| state.jobs.iter().filter(|job| fits(look, job)).count() as u64;
        let ended = if all_jobs {
            queue::RunCounts { done: total(Look::Done), failed: total(Look::Failed), stopped: total(Look::Stopped) }
        } else {
            state.run_counts.unwrap_or_else(|| self.timeline.counts(state))
        };
        [
            (Look::Running, total(Look::Running)),
            (Look::Waiting, total(Look::Waiting)),
            (Look::Done, ended.done),
            (Look::Failed, ended.failed),
            (Look::Stopped, ended.stopped),
        ]
        .into_iter()
        .filter(|(look, jobs)| !all_jobs || *jobs > 0 || !matches!(look, Look::Failed | Look::Stopped))
        .map(|(look, jobs)| Count { look, jobs, word: look.word().into(), picked: self.look == Some(look) })
        .collect()
    }
}

/// Paused jobs count as waiting.
fn fits(look: Look, job: &Job) -> bool {
    Look::of(job) == look || (look == Look::Waiting && job.is_waiting())
}

fn toggled<T: PartialEq>(now: &Option<T>, wanted: T) -> Option<T> {
    if now.as_ref() == Some(&wanted) { None } else { Some(wanted) }
}

fn project_hue(state: &State, project: &str) -> u8 {
    state.projects.iter().position(|p| p == project).unwrap_or(HUES).min(HUES) as u8
}

/// The same job can appear in a queue row, a stopped attempt and a new run.
/// The first member of a batch shares the batch hue, then each member advances one.
fn job_hue(id: &str) -> u8 {
    let Some(id) = id.strip_prefix('J') else { return HUES as u8 };
    let (submission, run) = id.split_once('.').unwrap_or((id, "1"));
    let index = |number: &str| number.parse::<u64>().ok()?.checked_sub(1).map(|n| n % HUES as u64);
    match (index(submission), index(run)) {
        (Some(first), Some(offset)) => ((first + offset) % HUES as u64) as u8,
        _ => HUES as u8,
    }
}

fn machine_name(state: &State, id: &str) -> String {
    state.machine(id).map_or(id, |m| &m.name).to_owned()
}
