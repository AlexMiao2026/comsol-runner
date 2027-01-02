mod actions;
mod chart;
mod controls;
mod detail;
mod drag;
mod finished;
mod list;
mod preferences;
mod preview;
mod reports;
mod schedule;
#[cfg(test)]
mod tests;
mod timeline;

pub use crate::shared::job::*;
pub use drag::QueuePreview;
pub use preferences::{LaneHeight, TimelineOptions};
pub use schedule::{Clip, Gap, Lane, LaneMeter, Mark, MeterKind, RamBar, Schedule};
pub use timeline::{RunCard, RunTimeline, RunTrack};

use crate::PageName;
use crate::shared::{Choice, HelperControl, Next};
use comsolq_shared::queue::{self, Job, JobState, RunRecord};
use comsolq_shared::{Answer, Request, State};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Five task colours, followed by neutral grey.
const HUES: usize = 5;

fn runtime(python: bool) -> &'static str {
    if python { "Python" } else { "COMSOL" }
}

fn recorded_runtime(run: &RunRecord) -> &'static str {
    if run.replay { "Replay" } else { runtime(run.python) }
}

/// The four presets in the desktop windows.
pub const SPANS: [(u32, &str); 4] = [(15, "15 min"), (60, "1 hour"), (240, "4 hours"), (1440, "24 hours")];

#[derive(Debug, Default)]
struct Filters {
    look: Option<Look>,
    project: Option<String>,
    find: String,
}

impl Filters {
    fn set_project(&mut self, name: String) {
        self.project = (!name.is_empty()).then_some(name);
    }

    fn matches_job(&self, state: &State, job: &Job) -> bool {
        list::matches_jobs(self, &[job]) && (self.look != Some(Look::Running) || last_seen(state, job).is_none())
    }

    fn matches_record(&self, run: &RunRecord) -> bool {
        self.look.is_none_or(|look| Look::from_state(run.state) == look)
            && self.project.as_ref().is_none_or(|project| *project == run.project)
            && (self.find.is_empty()
                || matches_run(
                    &self.find,
                    &[&*run.source, &run.id, &run.name, &run.project, &run.machine_name, recorded_runtime(run)]
                        .join(" "),
                    run.experiment.as_ref().map(|e| e.display_id.as_str()),
                ))
    }
}

#[derive(Debug, Default)]
pub struct Memory {
    /// The job or batch whose details are shown, and the run picked in it.
    open: Option<String>,
    run: Option<String>,
    /// Queen and Jobs share the report cache but remember different selections.
    other_selection: Option<String>,
    inspecting: bool,
    list_filters: Filters,
    timeline_filters: Filters,
    running_collapsed: bool,
    queued_collapsed: bool,
    preview_revision: u32,
    all_ended: bool,
    collapsed: bool,
    show_ram: bool,
    hide_next: bool,
    lane_heights: preferences::LaneHeights,
    axis: schedule::Axis,
    ticked: HashSet<String>,
    stop: Option<actions::PendingStop>,
    drag: Option<drag::Drag>,
    reports: reports::Reports,
    timeline: timeline::Pages,
    chart: chart::Chart,
}

/// What the owner does on this page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum QueueIntent {
    /// Show only what is in this state, or everything again.
    Look {
        look: Look,
    },
    /// Choose one project. An empty name restores All projects.
    Project {
        name: String,
    },
    Find {
        text: String,
    },
    TimelineLook {
        look: Look,
    },
    TimelineProject {
        name: String,
    },
    TimelineFind {
        text: String,
    },
    /// Minutes on the time axis, 0 for all.
    Span {
        minutes: u32,
    },
    Pan {
        forward: bool,
    },
    /// The first move supplies the grab point. Offset is always measured from that point.
    DragTimeline {
        start: Option<f64>,
        offset: f64,
    },
    Live,
    CompressIdle {
        enabled: bool,
    },
    /// Zoom in around a fraction of the time axis.
    Focus {
        at: f64,
    },
    /// Halve or double the visible duration around a fraction of the time axis.
    Zoom {
        at: f64,
        inward: bool,
    },
    /// Wheel and pinch keep Now fixed while following, and the pointer fixed in history.
    Wheel {
        at: f64,
        inward: bool,
    },
    /// The schedule has got this many pixels for its time axis.
    Width {
        pixels: f64,
    },
    /// Save the resized plots by lane ID. An empty list restores all default heights.
    ResizeLanes {
        heights: Vec<LaneHeight>,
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
    ToggleRunning,
    ToggleQueued,
    ToggleFinished,
    ShowRam {
        enabled: bool,
    },
    ShowNext {
        enabled: bool,
    },
    OlderRuns,
    RefreshLog,
    Tick {
        id: String,
        ticked: bool,
    },
    TickAll {
        ticked: bool,
    },
    /// Use the exact runs and settings shown when the editor opened.
    Edit {
        expected: String,
        value: QueueEdit,
    },
    /// A missing target means all ticked entries.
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
    OpenSettings {
        machine: String,
    },
    Files {
        job: String,
    },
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

    fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Waiting => "Queued",
            Self::Paused => "Paused",
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Stopped => "Stopped",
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
    pub choices: Vec<Vec<QueueField>>,
    pub reuse_lists: bool,
    pub counts: Vec<Count>,
    pub timeline_counts: Vec<Count>,
    pub timeline_projects: Vec<Project>,
    pub timeline_find: String,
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
    pub preview_revision: u32,
    pub running_title: String,
    pub running_collapsed: bool,
    pub queued_collapsed: bool,
    pub active: Vec<Row>,
    pub collapsed: bool,
    pub waiting_title: String,
    pub rows: Vec<Row>,
    pub finished_title: String,
    pub finished: Vec<Row>,
    pub tick_all: Option<QueueCheck>,
    pub bulk: Option<Box<QueueBulk>>,
    pub stop: Option<StopPrompt>,
    pub preview: Option<Box<QueuePreview>>,
    /// What the button for more ended jobs says. Empty: there are no more.
    pub more: String,
    /// Why the list is empty, if it is.
    pub nothing: String,
}

/// Keep only one previous pair of lists. Full frames always restart the cache.
#[derive(Default)]
pub(crate) struct Lists {
    waiting: Vec<Row>,
    finished: Vec<Row>,
    choices: Vec<Vec<QueueField>>,
    nothing: String,
}

impl Lists {
    pub(crate) fn available(&self) -> bool {
        !self.waiting.is_empty() || !self.finished.is_empty()
    }

    /// Only the active rows and schedule use live readings. Labels on completed rows change at midnight.
    pub fn unchanged(&self, state: &State, pulse: &comsolq_shared::updates::Pulse) -> bool {
        self.available()
            && pulse.jobs.is_empty()
            && pulse.next.is_none()
            && comsolq_shared::words::day(state.now) == comsolq_shared::words::day(pulse.now)
            && state.machines.len() == pulse.machines.len()
            && state.machines.iter().zip(&pulse.machines).all(|(old, new)| {
                old.id == new.id
                    && old.name == new.name
                    && old.system == new.system
                    && old.core_limit == new.core_limit
                    && old.memory_limit == new.memory_limit
                    && old.online == new.online
            })
    }

    pub fn compact(&mut self, view: &mut QueueView) {
        if view.reuse_lists {
            return;
        }
        self.nothing.clone_from(&view.nothing);
        if self.waiting == view.rows && self.finished == view.finished && self.choices == view.choices {
            if self.available() {
                view.reuse_lists = true;
                view.rows.clear();
                view.finished.clear();
                view.choices.clear();
            }
        } else if view.rows.len() + view.finished.len() <= 2048 {
            self.waiting.clone_from(&view.rows);
            self.finished.clone_from(&view.finished);
            self.choices.clone_from(&view.choices);
        } else {
            *self = Self::default();
        }
    }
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
    pub(crate) fn for_window(home: Option<&std::path::Path>) -> Self {
        let mut view = home.map(preferences::TimelineView::load).unwrap_or_default();
        Self {
            show_ram: view.show_ram,
            hide_next: view.hide_next,
            lane_heights: std::mem::take(&mut view.lane_heights),
            axis: schedule::Axis::restore(view),
            ..Self::default()
        }
    }

    pub(crate) fn timeline_view(&self) -> preferences::TimelineView {
        preferences::TimelineView {
            show_ram: self.show_ram,
            hide_next: self.hide_next,
            lane_heights: self.lane_heights.clone(),
            ..self.axis.preferences()
        }
    }

    pub fn act(&mut self, intent: QueueIntent, state: &State) -> Next {
        use QueueIntent::*;
        let selecting_project = matches!(intent, Project { .. } | TimelineProject { .. });
        if !matches!(intent, DragRow { .. } | Drop | Width { .. }) {
            self.drag = None;
        }
        match intent {
            Look { look } => {
                self.list_filters.look = toggled(&self.list_filters.look, look);
                if let Some(look) = self.list_filters.look {
                    *self.collapsed_group(look) = false;
                }
            }
            Project { name } => self.list_filters.set_project(name),
            Find { text } => self.list_filters.find = text,
            TimelineLook { look } => self.timeline_filters.look = toggled(&self.timeline_filters.look, look),
            TimelineProject { name } => self.timeline_filters.set_project(name),
            TimelineFind { text } => self.timeline_filters.find = text,
            Span { minutes } => self.axis.span(minutes),
            Pan { forward } => self.axis.pan(forward),
            DragTimeline { start, offset } => self.axis.drag(start, offset),
            Live => self.axis.live(),
            CompressIdle { enabled } => self.axis.compress_idle = enabled,
            Focus { at } => self.axis.focus(at),
            Zoom { at, inward } => self.axis.zoom(at, inward),
            Wheel { at, inward } => self.axis.wheel(at, inward),
            Width { pixels } => self.axis.width(pixels),
            ResizeLanes { heights } => self.lane_heights.resize(heights),
            Open { id } => {
                let group = self.jobs(state).find(|job| job.id == id).map(self::Look::of).or_else(|| {
                    self.plot_records(state)
                        .find(|run| timeline::job_key(run) == id)
                        .map(|r| self::Look::from_state(r.state))
                });
                let reveal = group.is_some_and(|look| std::mem::take(self.collapsed_group(look)));
                if self.selected_id() == Some(&id) && !reveal {
                    (self.open, self.run) = (None, None);
                } else {
                    self.open(id, state);
                    self.preview_revision = self.preview_revision.wrapping_add(1);
                }
                return self.show_log(state, true);
            }
            Pick { run } => {
                if self.jobs(state).any(|j| j.id == run && j.batch.is_some() && j.batch == self.open) {
                    self.run = toggled(&self.run, run);
                    return self.show_log(state, true);
                }
            }
            ToggleRunning => self.running_collapsed = !self.running_collapsed,
            ToggleQueued => self.queued_collapsed = !self.queued_collapsed,
            ToggleFinished => self.collapsed = !self.collapsed,
            ShowRam { enabled } => self.show_ram = enabled,
            ShowNext { enabled } => self.hide_next = !enabled,
            AllEnded => return self.history(),
            OlderRuns => return self.timeline.older(state),
            RefreshLog => return self.show_log(state, true),
            Tick { id, ticked } => self.tick(state, id, ticked),
            TickAll { ticked } => self.tick_all(state, ticked),
            Edit { expected, value } => return Self::edit(&expected, value),
            Command { target, command } => return self.command(state, target.as_deref(), command),
            ConfirmStop { keep, note } => return self.confirm(state, keep, note),
            CancelStop => self.stop = None,
            Step { id, down } => return self.step(state, &id, down),
            DragRow { id, anchor, after } => return self.drag_row(state, &id, &anchor, after),
            Drop => return self.drop_preview(state),
            CancelDrag => {}
            Pause { paused } => return Next::Ask(queue::Request::Pause { paused }.into()),
            OpenSettings { machine } => {
                if state.machine(&machine).is_some() && HelperControl::can_open_settings(state) {
                    return Next::Show(PageName::Settings, machine);
                }
            }
            Files { job } => {
                let folder = self.jobs(state).find(|j| j.id == job).map(|j| j.submission().to_owned());
                if comsolq_shared::work::valid_job_id(&job) {
                    return Next::Show(PageName::Files, folder.unwrap_or(job));
                }
            }
        }
        if self.reports.filters_changed(self) {
            self.reports.clear_history();
        }
        if selecting_project { self.first_project_run(state) } else { Next::Draw }
    }

    fn collapsed_group(&mut self, look: Look) -> &mut bool {
        match look {
            Look::Running => &mut self.running_collapsed,
            Look::Waiting | Look::Paused => &mut self.queued_collapsed,
            Look::Done | Look::Failed | Look::Stopped => &mut self.collapsed,
        }
    }

    /// Either panel can request a project whose runs only appear on older pages.
    pub(crate) fn first_project_run(&mut self, state: &State) -> Next {
        for project in [&self.list_filters.project, &self.timeline_filters.project].into_iter().flatten() {
            if state.project_counts.contains_key(project)
                && !self.timeline.records(state).iter().any(|run| &run.project == project)
            {
                return self.timeline.older(state);
            }
        }
        Next::Draw
    }

    pub(crate) fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        self.chart.answered(request, answer)
            || self.preview_answer(request, answer)
            || self.reports.answered(request, answer)
            || self.timeline.answered(request, answer)
    }

    pub(crate) fn chart_request(&mut self, state: &State) -> Option<Request> {
        if state.timeline.total <= self.timeline.records(state).len() as u64 {
            return None;
        }
        self.chart.request(self.axis.visible()?)
    }

    fn plot_records<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a RunRecord> {
        self.timeline.records(state).iter().chain(&self.chart.runs)
    }

    pub(crate) fn refresh(&mut self, state: &State) -> Next {
        self.chart.refresh(&state.timeline);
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
        (self.open, self.run) = match batch {
            Some(batch) => (Some(batch), Some(id)),
            None => (Some(id), None),
        };
    }

    fn selected_id(&self) -> Option<&str> {
        self.run.as_deref().or(self.open.as_deref())
    }

    /// Jobs has its own filters, but uses the same batch grouping and history as the timeline.
    pub(crate) fn enter_project(&mut self, name: String, state: &State) -> Next {
        self.list_filters = Filters::default();
        self.timeline_filters = Filters { project: Some(name.clone()), ..Filters::default() };
        self.act(QueueIntent::Project { name }, state)
    }

    pub fn inspect(&mut self, state: &State) -> (Vec<Row>, String, Option<StopPrompt>) {
        self.timeline.refresh(state);
        self.reconcile(state);
        let data = list::Data::new(state);
        let mut rows = list::active(self, &data, false);
        let mut queued = list::waiting_entries(state);
        list::sort_open(&mut queued);
        rows.extend(queued.iter().map(|entry| list::row(self, &data, entry, None)));
        rows.extend(finished::rows(self, &data, false));
        // Jobs and Projects group comparisons. Queen retains dispatch order.
        rows.sort_by(|a, b| match (a.experiment_id(), b.experiment_id()) {
            (Some(a), Some(b)) => comsolq_shared::experiment::compare_display(a, b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        });
        (rows, self.timeline.more(state), self.stop.as_ref().map(|stop| stop.prompt.clone()))
    }

    pub(crate) fn choose(&mut self, id: String, state: &State) -> Next {
        if self.selected_id() == Some(&id) {
            return Next::Draw;
        }
        self.open(id, state);
        self.show_log(state, true)
    }

    pub(crate) fn switch_selection(&mut self, inspecting: bool, requested: Option<String>, state: &State) -> Next {
        if self.inspecting == inspecting {
            return requested.map_or(Next::Draw, |id| self.choose(id, state));
        }
        self.inspecting = inspecting;
        let previous = self.other_selection.take();
        self.other_selection = self.selected_id().map(str::to_owned);
        match requested.or(previous) {
            Some(id) => self.open(id, state),
            None => (self.open, self.run) = (None, None),
        }
        self.show_log(state, false)
    }

    pub fn view(&mut self, state: &State) -> QueueView {
        self.project_view(state, false, false, None)
    }

    /// Commands can list whole submissions, including running and ended jobs.
    pub fn list(&mut self, state: &State) -> QueueView {
        self.project_view(state, true, false, None)
    }

    pub fn desktop(&mut self, state: &State) -> QueueView {
        self.desktop_update(state, None)
    }

    pub(crate) fn desktop_update(&mut self, state: &State, cached: Option<&Lists>) -> QueueView {
        // An open preview can include live details even for an otherwise unchanged group.
        let cached = cached.filter(|_| self.selected_id().is_none());
        let mut page = self.project_view(state, false, true, cached);
        for row in &mut page.rows {
            let fields = &mut row.controls.fields;
            if fields.is_empty() {
                continue;
            }
            let index = page.choices.iter().position(|options| options == fields);
            if index.is_none() && page.choices.len() >= 64 {
                continue;
            }
            let index = index.unwrap_or_else(|| {
                page.choices.push(std::mem::take(fields));
                page.choices.len() - 1
            });
            fields.clear();
            row.controls.group = Some(index as u32);
        }
        page
    }

    fn project_view(&mut self, state: &State, all_jobs: bool, desktop: bool, cached: Option<&Lists>) -> QueueView {
        self.timeline.refresh(state);
        let mut projects = state.projects.clone();
        if !all_jobs {
            let mut seen: HashSet<_> = state.projects.iter().collect();
            for name in state
                .jobs
                .iter()
                .map(|j| &j.project)
                .chain(state.project_counts.keys())
                .chain(self.timeline.records(state).iter().map(|r| &r.project))
            {
                if seen.insert(name) {
                    projects.push(name.clone());
                }
            }
            // A cleared history or a new queue can remove the selected option entirely.
            for filters in [&mut self.list_filters, &mut self.timeline_filters] {
                if filters.project.as_ref().is_some_and(|name| !seen.contains(name)) {
                    filters.project = None;
                }
            }
        }
        self.reconcile(state);
        let data = list::Data::new(state);
        let mut list = if let Some(previous) = cached {
            list::List { rows: Vec::new(), more: String::new(), nothing: previous.nothing.clone() }
        } else if all_jobs {
            list::all(self, &data)
        } else {
            list::waiting(self, &data)
        };
        let mut finished = if all_jobs || cached.is_some() { Vec::new() } else { finished::rows(self, &data, true) };
        let mut active = if all_jobs { vec![] } else { list::active(self, &data, true) };
        if !all_jobs
            && let Some(id) = self.selected_id()
            && let Some(row) = active.iter_mut().chain(&mut list.rows).chain(&mut finished).find(|r| r.detail.is_some())
        {
            row.preview = preview::facts(self, state, row, id);
        }
        let rows = cached.map_or(&list.rows, |previous| &previous.waiting);
        let ended = cached.map_or(finished.len(), |previous| previous.finished.len());
        let waiting = rows
            .iter()
            .flat_map(|r| &r.progress.parts)
            .filter(|part| matches!(part.look, Look::Waiting | Look::Paused))
            .map(|part| part.runs)
            .sum::<u32>();
        let options = |filters: &Filters| {
            projects
                .iter()
                .map(|project| Project {
                    hue: project_hue(state, project),
                    choice: Choice { name: project.clone(), picked: filters.project.as_ref() == Some(project) },
                })
                .collect()
        };
        let counts = self.counts(state, all_jobs, &self.list_filters);
        let timeline_counts = if self.timeline_filters.project == self.list_filters.project {
            counts
                .iter()
                .cloned()
                .map(|mut count| {
                    count.picked = self.timeline_filters.look == Some(count.look);
                    count
                })
                .collect()
        } else {
            self.counts(state, all_jobs, &self.timeline_filters)
        };
        QueueView {
            choices: Vec::new(),
            reuse_lists: cached.is_some(),
            counts,
            timeline_counts,
            timeline_projects: options(&self.timeline_filters),
            timeline_find: self.timeline_filters.find.clone(),
            finish: if state.paused { "Paused, nothing new starts".into() } else { String::new() },
            paused: state.paused,
            spans: self.options().spans,
            timeline: if desktop {
                RunTimeline { title: String::new(), tracks: vec![], more: self.timeline.more(state) }
            } else {
                self.timeline.view(state, self.timeline_filters.project.as_deref())
            },
            schedule: schedule::view(self, &data, rows),
            projects: options(&self.list_filters),
            find: self.list_filters.find.clone(),
            tick_all: if self.queued_collapsed { None } else { self.check_all(rows) },
            bulk: self.bulk(&data).map(Box::new),
            stop: self.stop.as_ref().map(|stop| stop.prompt.clone()),
            preview: self.preview().map(Box::new),
            selected: if all_jobs { None } else { list::selected(self, &data).map(Box::new) },
            preview_revision: self.preview_revision,
            running_title: format!("Running · {}", active.len()),
            running_collapsed: self.running_collapsed,
            queued_collapsed: self.queued_collapsed,
            active,
            collapsed: self.collapsed,
            waiting_title: format!("Queued · {waiting}"),
            rows: list.rows,
            finished_title: format!("Finished · {ended}"),
            finished,
            more: list.more,
            nothing: list.nothing,
        }
    }

    fn counts(&self, state: &State, all_jobs: bool, filters: &Filters) -> Vec<Count> {
        let total = |look| {
            state
                .jobs
                .iter()
                .filter(|job| {
                    fits(look, job)
                        && (all_jobs || filters.project.as_ref().is_none_or(|p| p == &job.project))
                        && (all_jobs || look != Look::Running || last_seen(state, job).is_none())
                })
                .count() as u64
        };
        let ended = if all_jobs {
            queue::RunCounts { done: total(Look::Done), failed: total(Look::Failed), stopped: total(Look::Stopped) }
        } else {
            self.timeline.counts(state, filters.project.as_deref())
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
        .map(|(look, jobs)| Count {
            look,
            jobs,
            word: if !all_jobs && look == Look::Waiting { "queued" } else { look.word() }.into(),
            picked: filters.look == Some(look),
        })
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
