use crate::files::{self, FilesIntent, FilesView};
use crate::jobs::{self, JobsIntent, JobsView};
use crate::link::{Link, Question, Source};
use crate::projects::{self, ProjectsIntent, ProjectsView};
use crate::queue::{self, QueueIntent, QueueView};
use crate::settings::{self, SettingsIntent, SettingsView};
use crate::shared::{Choice, Next, Sidebar};
use comsolq_shared::connection::Unreachable;
use comsolq_shared::work::{Action, Context};
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

const NOTE: Duration = Duration::from_secs(6);
const NOTE_WITH_UNDO: Duration = Duration::from_secs(12);
const CLEAN_UNDO: Duration = Duration::from_secs(10 * 60);

pub trait Screen: Send + 'static {
    fn show(&self, view: View);

    fn compact(&self) -> bool {
        false
    }

    /// A desktop can update the chrome without rebuilding a file tree.
    fn files_status(&self, _title: String, _clock: String, _free: String, _sidebar: Sidebar) -> bool {
        false
    }
}

/// What the owner does.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Intent {
    Show {
        page: PageName,
    },
    /// A sidebar shortcut to a computer or the memory recorder.
    Preferences {
        machine: Option<String>,
    },
    Queue(QueueIntent),
    Jobs(JobsIntent),
    Projects(ProjectsIntent),
    ProjectQueue {
        name: String,
    },
    ProjectFiles {
        name: String,
    },
    Files(FilesIntent),
    Settings(SettingsIntent),
    /// Takes back the change that the note is about.
    Undo {
        number: String,
    },
    StartEngine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum PageName {
    #[default]
    Queue,
    Jobs,
    Projects,
    Files,
    Settings,
}

/// Everything there is to draw.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct View {
    /// For the bar of the window: how much runs and waits.
    pub title: String,
    pub tabs: Vec<Tab>,
    pub sidebar: Sidebar,
    #[serde(rename = "timelineOptions")]
    pub timeline_options: queue::TimelineOptions,
    /// Nothing until the engine has answered for the first time.
    pub page: Option<Page>,
    /// The time of what is shown.
    pub clock: String,
    pub lost: Option<Lost>,
    /// Everything shown is made up.
    pub example: bool,
    pub note: Option<Note>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Tab {
    pub page: PageName,
    pub choice: Choice,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Page {
    Queue(QueueView),
    Jobs(JobsView),
    Projects(ProjectsView),
    Files(FilesView),
    Settings(SettingsView),
}

/// The engine does not answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Lost {
    pub text: String,
    /// What the button to start it says. Empty: starting it does not help.
    pub start: String,
}

/// What came of the last change.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Note {
    pub text: String,
    pub bad: bool,
    /// Pass this number back with Undo. A delayed click must never undo a different change.
    pub undo: Option<String>,
}

pub(crate) enum Event {
    State(Box<State>),
    Pulse(Box<comsolq_shared::updates::Pulse>),
    Visible(bool),
    Lost(Unreachable),
    Answer(Question, Answer),
    Started(u64, Result<(), String>),
    Intent(Intent),
    Redraw,
    Close,
}

/// Lives as long as the window is open. All of its work is done on a thread of its own.
pub struct Window {
    events: Sender<Event>,
}

impl Window {
    pub fn open(source: Source, screen: impl Screen) -> Self {
        let (events, inbox) = mpsc::channel();
        let link = Link::new(source, events.clone());
        thread::spawn(move || Desk::new(link).work(&inbox, &screen));
        Self { events }
    }

    pub fn send(&self, intent: Intent) {
        self.tell(Event::Intent(intent));
    }

    /// The front end has begun anew and needs the view again.
    pub fn redraw(&self) {
        self.tell(Event::Redraw);
    }

    pub fn set_visible(&self, visible: bool) {
        self.tell(Event::Visible(visible));
    }

    fn tell(&self, event: Event) {
        // Nobody listens any more only while the program ends.
        let _ = self.events.send(event);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.tell(Event::Close);
    }
}

struct Desk {
    link: Link,
    compact: bool,
    page: PageName,
    queue: queue::Memory,
    jobs: jobs::Memory,
    projects: projects::Memory,
    files: files::Memory,
    settings: settings::Memory,
    state: Option<Box<State>>,
    lost: Option<Unreachable>,
    starting: bool,
    /// Brief notes cover the last cleaning while they are visible.
    notes: Vec<Posted>,
}

struct Posted {
    note: Note,
    page: PageName,
    change: u64,
    cleaning: bool,
    late_edit: bool,
    until: Instant,
}

impl Desk {
    fn new(link: Link) -> Self {
        Self {
            queue: queue::Memory::for_window(link.home()),
            jobs: jobs::Memory::default(),
            projects: projects::Memory::default(),
            link,
            compact: false,
            page: PageName::default(),
            files: files::Memory::default(),
            settings: settings::Memory::default(),
            state: None,
            lost: None,
            starting: false,
            notes: Vec::new(),
        }
    }

    fn work(mut self, inbox: &Receiver<Event>, screen: &impl Screen) {
        self.compact = screen.compact();
        let mut visible = true;
        let mut status = None;
        let mut lists = queue::Lists::default();
        let mut next_zoom = Instant::now();
        loop {
            let mut draw = false;
            let mut reuse_lists = self.compact && self.page == PageName::Queue && lists.available();
            let first = match self.notes.iter().min_by_key(|posted| posted.until) {
                Some(posted) => inbox.recv_timeout(posted.until.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match first {
                Ok(event) => {
                    // The first wheel step draws immediately. Within the next 120 Hz frame,
                    // keep every step and its anchor but project and save just the final scale.
                    let mut batch = Some(event);
                    let mut zoom = false;
                    let mut closing = false;
                    let mut previous = None;
                    while let Some(event) = batch.take() {
                        if matches!(event, Event::Close) {
                            closing = true;
                            break;
                        }
                        let wheel = matches!(&event, Event::Intent(Intent::Queue(QueueIntent::Wheel { .. })));
                        zoom |= wheel;
                        if matches!(&event, Event::Intent(Intent::Queue(_))) && previous.is_none() {
                            previous = Some(self.queue.timeline_view());
                        }
                        reuse_lists &= match &event {
                            Event::Pulse(pulse) => {
                                self.state.as_deref().is_some_and(|state| lists.unchanged(state, pulse))
                            }
                            Event::Intent(Intent::Queue(
                                QueueIntent::Wheel { .. } | QueueIntent::DragTimeline { .. },
                            )) => true,
                            _ => false,
                        };
                        if matches!(&event, Event::Redraw | Event::Visible(_) | Event::State(_)) {
                            lists = queue::Lists::default();
                        }
                        match &event {
                            Event::Visible(show) => {
                                draw |= *show && !visible;
                                visible = *show;
                            }
                            Event::Pulse(_) if self.page == PageName::Files => {}
                            Event::Answer(q, _) if self.page == PageName::Files && q.read() && q.page != self.page => {}
                            Event::Answer(q, _)
                                if matches!(
                                    q.request,
                                    Request::Files(comsolq_shared::files::Request::Index { .. })
                                ) => {}
                            _ => draw = true,
                        }
                        let index = matches!(&event, Event::Answer(q, _) if matches!(q.request, Request::Files(comsolq_shared::files::Request::Index {..})));
                        self.take(event);
                        draw |= index && self.page == PageName::Files && !self.files.reading();
                        batch = if wheel && visible && Instant::now() < next_zoom {
                            inbox.recv_timeout(next_zoom.saturating_duration_since(Instant::now())).ok()
                        } else {
                            inbox.try_recv().ok()
                        };
                    }
                    if let Some(before) = previous {
                        let after = self.queue.timeline_view();
                        if before != after
                            && let Some(home) = self.link.home()
                            && let Err(error) = after.save(home)
                        {
                            let change = self.link.new_change();
                            let message = format!("Could not save the timeline view. {error}");
                            self.post(PageName::Queue, change, Answer::refused(message), false);
                        }
                    }
                    if closing {
                        return;
                    }
                    if zoom {
                        next_zoom = Instant::now() + Duration::from_micros(8_333);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    draw = true;
                    reuse_lists = false;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let notes = self.notes.len();
            self.expire(Instant::now());
            if !visible {
                continue;
            }
            draw |= notes != self.notes.len();
            if self.page == PageName::Files
                && self.lost.is_none()
                && let Some(state) = self.state.as_deref()
            {
                let current = (
                    title(state),
                    words::clock(state.now),
                    files::free(state),
                    words::day(state.now),
                    Sidebar::from_state(state),
                );
                if !draw && status.as_ref() != Some(&current) {
                    draw = status.as_ref().is_none_or(|old| old.3 != current.3)
                        || !screen.files_status(
                            current.0.clone(),
                            current.1.clone(),
                            current.2.clone(),
                            current.4.clone(),
                        );
                }
                status = Some(current);
            } else {
                status = None;
            }
            if draw {
                let mut view = self.project(reuse_lists.then_some(&lists));
                if self.compact
                    && let Some(Page::Queue(queue)) = &mut view.page
                {
                    lists.compact(queue);
                } else {
                    lists = queue::Lists::default();
                }
                screen.show(view);
            }
        }
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::State(state) => {
                let queue = self.queue.refresh(&state);
                let files = self.files.refresh(&state);
                (self.state, self.lost) = (Some(state), None);
                self.go_on(PageName::Queue, queue);
                self.go_on(PageName::Files, files);
            }
            Event::Visible(_) => {}
            Event::Pulse(update) => {
                if let Some(state) = self.state.as_deref_mut() {
                    update.apply(state);
                    let next = self.queue.refresh(state);
                    self.go_on(PageName::Queue, next);
                }
            }
            Event::Lost(why) => self.lost = Some(why),
            Event::Answer(question, answer) => self.answered(question, answer),
            Event::Started(change, result) => {
                self.starting = false;
                if let Err(why) = result {
                    self.post(self.page, change, Answer::refused(why), false);
                }
            }
            Event::Intent(intent) => self.act(intent),
            Event::Redraw | Event::Close => {}
        }
    }

    fn act(&mut self, intent: Intent) {
        let nothing = State::default();
        let state = self.state.as_deref().unwrap_or(&nothing);
        match intent {
            Intent::Show { page } => {
                self.show(page, None);
                if page == PageName::Files
                    && let Some(state) = self.state.as_deref()
                {
                    let next = self.files.enter(state);
                    self.go_on(page, next);
                }
            }
            Intent::Preferences { machine } => {
                self.show(PageName::Settings, machine.clone());
                self.settings.visit = self.settings.visit.wrapping_add(1);
            }
            Intent::Queue(intent) => {
                let next = self.queue.act(intent, state);
                self.go_on(PageName::Queue, next);
            }
            Intent::Projects(intent) => self.projects.act(intent),
            Intent::ProjectQueue { name } => {
                let next = self.queue.enter_project(name, state);
                self.show(PageName::Queue, None);
                self.go_on(PageName::Queue, next);
            }
            Intent::ProjectFiles { name } => {
                self.show(PageName::Files, None);
                self.act(Intent::Files(FilesIntent::Find { text: String::new() }));
                self.act(Intent::Files(FilesIntent::Project { name: Some(name) }));
                if let Some(state) = self.state.as_deref() {
                    let next = self.files.enter(state);
                    self.go_on(PageName::Files, next);
                }
            }
            Intent::Jobs(intent) => {
                let selected = self.jobs.act(intent, self.page != PageName::Jobs);
                self.show(PageName::Jobs, selected);
            }
            Intent::Files(intent) => {
                let result = if self.link.is_example() && matches!(intent, FilesIntent::Reveal { .. }) {
                    Err(crate::example::READ_ONLY.into())
                } else {
                    self.files.act(intent, state)
                };
                match result {
                    Ok(next) => self.go_on(PageName::Files, next),
                    Err(why) => {
                        let change = self.link.new_change();
                        self.post(PageName::Files, change, Answer::refused(why), false);
                    }
                }
            }
            Intent::Settings(intent) => {
                let next = self.settings.act(intent);
                self.go_on(PageName::Settings, next);
            }
            Intent::Undo { number } => {
                self.expire(Instant::now());
                if let Some(posted) = self.notes.last()
                    && posted.note.undo.as_ref() == Some(&number)
                    && let Ok(number) = number.parse()
                {
                    self.link.ask(posted.page, Request::Undo { number, context: Context::owner() });
                    self.notes.pop();
                }
            }
            Intent::StartEngine => {
                if !self.link.is_example() && !self.starting {
                    self.starting = true;
                    self.link.start_engine();
                }
            }
        }
    }

    fn show(&mut self, page: PageName, inspect: Option<String>) {
        if self.page == PageName::Queue
            && page != self.page
            && let Some(state) = self.state.as_deref()
        {
            self.queue.act(QueueIntent::CancelDrag, state);
        }
        if self.page == PageName::Files && page != PageName::Files {
            self.files.leave();
        }
        self.page = page;
        if page == PageName::Settings {
            self.settings.focus = inspect;
            return;
        }
        if matches!(page, PageName::Jobs | PageName::Queue) {
            let nothing = State::default();
            let state = self.state.as_deref().unwrap_or(&nothing);
            let next = self.queue.switch_selection(page == PageName::Jobs, inspect, state);
            self.go_on(page, next);
        }
    }

    fn go_on(&mut self, origin: PageName, next: Next) {
        match next {
            Next::Draw => {}
            Next::Refuse(message) => {
                let change = self.link.new_change();
                self.post(origin, change, Answer::refused(message), false);
            }
            Next::Ask(request) => self.link.ask(origin, request),
            Next::Show(PageName::Files, job) => {
                self.show(PageName::Files, None);
                if let Some(state) = self.state.as_deref() {
                    let next = self.files.arrive(&job, state);
                    self.go_on(PageName::Files, next);
                }
            }
            Next::Show(page, target) => self.show(page, Some(target)),
        }
    }

    fn answered(&mut self, question: Question, answer: Answer) {
        if !self.link.finished(&question) {
            return;
        }
        let Question { page, ref request, change } = question;
        let handled = match page {
            PageName::Queue | PageName::Jobs => self.queue.answered(request, &answer),
            PageName::Projects => false,
            PageName::Files => self.files.answered(request, &answer),
            PageName::Settings => self.settings.answered(request, &answer),
        };
        if matches!(request, Request::Files(comsolq_shared::files::Request::Index { .. })) {
            let next = self.files.next_page();
            self.go_on(PageName::Files, next);
        }
        if handled
            && self.page == PageName::Queue
            && matches!(request, Request::Queue(comsolq_shared::queue::Request::Timeline { .. }))
            && let Some(state) = self.state.as_deref()
        {
            let next = self.queue.first_project_run(state);
            self.go_on(PageName::Queue, next);
        }
        if handled || (question.read() && page != self.page) {
            return;
        }
        if !self.link.latest(change)
            && let Some(message) = question.edit_error(&answer)
        {
            // The newer change can finish on either side of this refusal. Keep its Undo separate.
            let note = Note { text: format!("An earlier edit failed. {message}"), bad: true, undo: None };
            self.insert(Posted { note, page, change, cleaning: false, late_edit: true, until: Instant::now() + NOTE });
            return;
        }
        let cleaning = matches!(request, Request::Work(work) if matches!(work.action, Action::Clean { .. }));
        self.post(page, change, answer, cleaning);
    }

    fn post(&mut self, page: PageName, change: u64, answer: Answer, cleaning: bool) {
        let (mut text, bad, undo) = match answer {
            Answer::Done { message, undo } => (message, false, undo),
            Answer::Report(report) => (report.message, report.code != 0, report.undo),
            Answer::Refused { message } => (message, true, None),
            Answer::Inside { .. }
            | Answer::Folder { .. }
            | Answer::State(_)
            | Answer::Pulse(_)
            | Answer::Notice
            | Answer::Index(_) => return,
        };
        let cleaning = cleaning && undo.is_some();
        if self.link.latest(change) {
            self.notes.retain(|posted| {
                posted.cleaning || posted.late_edit || (posted.change == change && posted.note.undo.is_some())
            });
        } else if !cleaning {
            return;
        }
        let time = if cleaning {
            // The command also lists every deleted path. The window already showed them in the preview.
            text.truncate(text.find('\n').unwrap_or(text.len()));
            CLEAN_UNDO
        } else if undo.is_some() {
            NOTE_WITH_UNDO
        } else {
            NOTE
        };
        let note = Note { text, bad, undo: undo.map(|number| number.to_string()) };
        self.insert(Posted { note, page, change, cleaning, late_edit: false, until: Instant::now() + time });
    }

    fn insert(&mut self, entry: Posted) {
        let index = self.notes.partition_point(|posted| posted.change <= entry.change);
        self.notes.insert(index, entry);
    }

    fn visible_note(&self) -> Option<Note> {
        let (latest, earlier) = self.notes.split_last()?;
        let mut note = latest.note.clone();
        for conflict in earlier.iter().rev().filter(|posted| posted.late_edit) {
            note.text = format!("{}\n{}", conflict.note.text, note.text);
            note.bad = true;
        }
        Some(note)
    }

    fn expire(&mut self, now: Instant) {
        self.notes.retain(|posted| now < posted.until);
    }

    #[cfg(test)]
    fn view(&mut self) -> View {
        self.project(None)
    }

    fn project(&mut self, cached: Option<&queue::Lists>) -> View {
        let state = self.state.as_deref();
        let page = state.map(|state| match self.page {
            PageName::Queue => {
                let view = if self.compact { self.queue.desktop_update(state, cached) } else { self.queue.view(state) };
                if self.lost.is_none()
                    && !self.link.is_example()
                    && let Some(request) = self.queue.chart_request(state)
                {
                    self.link.ask(PageName::Queue, request);
                }
                Page::Queue(view)
            }
            PageName::Jobs => {
                let (rows, more, stop) = self.queue.inspect(state);
                let mut jobs = self.jobs.view(rows, more, stop);
                // A filter or a state change can remove the selected job. Pick the first visible one.
                if jobs.selected.is_none()
                    && let Some(first) = jobs.rows.first()
                {
                    if let Next::Ask(request) = self.queue.choose(first.id.clone(), state) {
                        self.link.ask(PageName::Jobs, request);
                    }
                    let (rows, more, stop) = self.queue.inspect(state);
                    jobs = self.jobs.view(rows, more, stop);
                }
                Page::Jobs(jobs)
            }
            PageName::Projects => {
                let (rows, more, _) = self.queue.inspect(state);
                Page::Projects(self.projects.view(state, rows, more))
            }
            PageName::Files => Page::Files(self.files.view(state)),
            PageName::Settings => Page::Settings(self.settings.view(state)),
        });
        View {
            title: state.map_or("COMSOL runner".into(), title),
            timeline_options: self.queue.options(),
            sidebar: state.map(Sidebar::from_state).unwrap_or_default(),
            tabs: [
                (PageName::Queue, "Queen"),
                (PageName::Jobs, "Jobs"),
                (PageName::Projects, "Projects"),
                (PageName::Files, "Files"),
                (PageName::Settings, "Settings"),
            ]
            .map(|(page, name)| Tab { page, choice: Choice { name: name.into(), picked: page == self.page } })
            .into(),
            page,
            clock: match (state, &self.lost) {
                (Some(state), None) => words::clock(state.now),
                (Some(state), Some(_)) => format!("Last state of {}", words::clock(state.now)),
                (None, _) => String::new(),
            },
            lost: self.lost.as_ref().map(|why| self.lost(why)),
            example: self.link.is_example(),
            note: self.visible_note(),
        }
    }

    fn lost(&self, why: &Unreachable) -> Lost {
        let (text, start) = match why {
            Unreachable::NotRunning if self.starting => ("The engine starts.".into(), ""),
            Unreachable::NotRunning => (why.to_string(), "Start it"),
            Unreachable::Broken(_) => ("The engine does not answer.".into(), ""),
            Unreachable::OtherVersion { .. } => (why.to_string(), ""),
        };
        Lost { text, start: start.into() }
    }
}

fn title(state: &State) -> String {
    let running = state.jobs.iter().filter(|j| j.is_active() && queue::last_seen(state, j).is_none()).count();
    let waiting = state.jobs.iter().filter(|j| j.is_waiting()).count();
    if running + waiting == 0 {
        "COMSOL runner".into()
    } else {
        format!("{running} running, {waiting} waiting - COMSOL runner")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_shared::work::Report;

    fn example() -> (Desk, Receiver<Event>) {
        let (news, inbox) = mpsc::channel();
        let mut desk = Desk::new(Link::new(Source::Example, news));
        desk.take(inbox.try_recv().unwrap());
        (desk, inbox)
    }

    #[test]
    fn wheel_burst_keeps_all_steps_and_reuses_only_unchanged_lists() {
        struct Frames(Sender<View>);
        impl Screen for Frames {
            fn compact(&self) -> bool {
                true
            }
            fn show(&self, view: View) {
                self.0.send(view).unwrap();
            }
        }
        let (desk, _inbox) = example();
        let (events, inbox) = mpsc::channel();
        let (frames, views) = mpsc::channel();
        events.send(Event::Redraw).unwrap();
        let worker = thread::spawn(move || desk.work(&inbox, &Frames(frames)));
        let next = || {
            let Some(Page::Queue(page)) = views.recv_timeout(Duration::from_secs(5)).unwrap().page else { panic!() };
            page
        };
        let first = next();
        assert!(!first.rows.is_empty() || !first.finished.is_empty());
        let send = |action| events.send(Event::Intent(Intent::Queue(action))).unwrap();
        for _ in 0..3 {
            send(QueueIntent::Wheel { at: 0.3, inward: true });
        }
        let mut expected = example().0;
        expected.view();
        for _ in 0..3 {
            expected.act(Intent::Queue(QueueIntent::Wheel { at: 0.3, inward: true }));
        }
        let Some(Page::Queue(zoom)) = expected.view().page else { panic!() };
        for _ in 0..3 {
            let page = next();
            assert!(page.reuse_lists && page.schedule.live);
            if page.schedule.short_range == zoom.schedule.short_range {
                send(QueueIntent::Find { text: "no matching jobs".into() });
                let filtered = next();
                assert!(!filtered.reuse_lists && filtered.rows.is_empty() && filtered.finished.is_empty());
                events.send(Event::Close).unwrap();
                worker.join().unwrap();
                return;
            }
        }
        panic!("The final wheel step was lost");
    }

    /// The target of the run that the Queen has open, wherever its row is listed.
    fn opened(view: &QueueView) -> Option<String> {
        let rows = view.selected.as_deref().into_iter().chain(&view.active).chain(&view.rows).chain(&view.finished);
        rows.filter_map(|row| row.detail.as_ref()).find_map(|detail| detail.controls.target.clone())
    }

    #[test]
    fn experiment_groups_keep_action_keys_and_filter_whole_fields_without_reordering_queen() {
        use comsolq_shared::experiment::Experiment;
        let (mut desk, _inbox) = example();
        let state = desk.state.as_mut().unwrap();
        for (id, set, machine) in
            [("J143.1", 2, Some("M")), ("J143.2", 2, Some("W")), ("J143.3", 10, None), ("J143.4", 1, None)]
        {
            let experiment =
                Experiment::new("SC".into(), 8, 1, set, Some("clip".into()), None, machine.map(str::to_owned));
            state.jobs.iter_mut().find(|job| job.id == id).unwrap().experiment = Some(experiment.clone());
            if let Some(record) = state.timeline.runs.iter_mut().find(|record| record.id == id) {
                record.experiment = Some(experiment);
            }
        }
        desk.act(Intent::Queue(QueueIntent::Find { text: "SC8".into() }));
        let Some(Page::Queue(queen)) = desk.view().page else { panic!() };
        assert_eq!(queen.rows.iter().map(|r| r.display_id.as_str()).collect::<Vec<_>>(), ["SC8.1.10", "SC8.1.1"]);
        assert_eq!(queen.rows[0].controls.target.as_deref(), Some("J143.3"));
        desk.act(Intent::Show { page: PageName::Jobs });
        desk.act(Intent::Jobs(JobsIntent::Find { text: "sc8.1".into() }));
        let Some(Page::Jobs(jobs)) = desk.view().page else { panic!() };
        assert_eq!(
            jobs.rows.iter().map(|r| r.display_id.as_str()).collect::<Vec<_>>(),
            ["SC8.1.1", "SC8.1.2-M", "SC8.1.2-W", "SC8.1.10"]
        );
        assert_eq!(jobs.rows[1].group, "SC8.1.2 · clip");
        assert!(jobs.rows[2].group.is_empty());
        desk.act(Intent::Jobs(JobsIntent::Find { text: "SC8.1.1".into() }));
        let Some(Page::Jobs(one)) = desk.view().page else { panic!() };
        assert_eq!(one.rows.len(), 1);
        assert_eq!(one.rows[0].id, "J143.4");
        desk.act(Intent::Show { page: PageName::Projects });
        desk.act(Intent::Projects(ProjectsIntent::Find { text: "SC8.1.2-W".into() }));
        let Some(Page::Projects(projects)) = desk.view().page else { panic!() };
        let runs = projects.selected.unwrap().runs;
        assert_eq!(runs.len(), 1);
        assert_eq!((&*runs[0].id, &*runs[0].badge, &*runs[0].group), ("J143.2", "SC8.1.2-W", "SC8.1.2 · clip"));
        assert!(runs[0].about.contains("J143.2"));
    }

    #[test]
    fn projects_open_the_same_queue_filter_twice_and_scope_files() {
        use crate::projects::{ProjectFilter, ProjectMode};
        let (mut desk, inbox) = example();
        let projects = |desk: &mut Desk| {
            desk.act(Intent::Show { page: PageName::Projects });
            let Some(Page::Projects(view)) = desk.view().page else { panic!() };
            view.selected.unwrap()
        };
        let first = projects(&mut desk);
        desk.act(Intent::Projects(ProjectsIntent::Runs { mode: ProjectMode::Active }));
        assert_eq!(projects(&mut desk).mode, ProjectMode::Active);
        // Only one project has a failed run, so the filter moves the selection and starts its runs anew.
        desk.act(Intent::Projects(ProjectsIntent::Filter { filter: ProjectFilter::Failed }));
        let failed = projects(&mut desk);
        assert_ne!(failed.name, first.name);
        assert_eq!(failed.mode, ProjectMode::All);
        assert!(failed.runs.iter().any(|run| run.look == queue::Look::Failed));
        assert!(failed.runs.iter().any(|run| run.look == queue::Look::Waiting));
        desk.act(Intent::Projects(ProjectsIntent::Filter { filter: ProjectFilter::All }));
        let kept = projects(&mut desk);
        assert_eq!((kept.name.as_str(), kept.mode), (failed.name.as_str(), ProjectMode::All));

        for name in [failed.name, first.name] {
            let folders = desk.state.as_ref().unwrap().folders.iter().filter(|f| f.project == name).count();
            for _ in 0..2 {
                desk.act(Intent::ProjectQueue { name: name.clone() });
                let Some(Page::Queue(queue)) = desk.view().page else { panic!() };
                let picked: Vec<_> =
                    queue.projects.iter().filter(|p| p.choice.picked).map(|p| &p.choice.name).collect();
                assert_eq!(picked, [&name]);
                let rows: Vec<_> = queue.active.iter().chain(&queue.rows).chain(&queue.finished).collect();
                assert!(!rows.is_empty() && rows.iter().all(|row| row.project == name));
                projects(&mut desk);
                desk.act(Intent::ProjectFiles { name: name.clone() });
                while let Ok(event) = inbox.try_recv() {
                    desk.take(event);
                }
                let Some(Page::Files(files)) = desk.view().page else { panic!() };
                let picked: Vec<_> = files.projects.iter().filter(|p| p.picked).map(|p| &p.name).collect();
                assert_eq!(picked, [&name]);
                assert_eq!(files.folders, words::plural(folders as i64, "job"));
                projects(&mut desk);
            }
        }
    }

    #[test]
    fn project_totals_count_history_once_and_keep_last_seen_runs_out_of_running() {
        let (mut desk, _inbox) = example();
        let count = |detail: &projects::ProjectDetail, label: &str| {
            detail.counts.iter().find(|count| count.label == label).unwrap().value.clone()
        };
        let projects = |desk: &mut Desk| {
            desk.act(Intent::Show { page: PageName::Projects });
            let Some(Page::Projects(view)) = desk.view().page else { panic!() };
            view
        };
        let before = projects(&mut desk);
        let detail = before.selected.unwrap();
        let shown_done = detail.runs.iter().filter(|run| run.look == queue::Look::Done).count();
        assert_eq!(count(&detail, "Done"), shown_done.to_string());
        assert_eq!(count(&detail, "Running"), "2");
        assert_eq!(desk.view().title, "4 running, 34 waiting - COMSOL runner");

        // The project's history includes the runs that are also shown as rows.
        let state = desk.state.as_mut().unwrap();
        let history = comsolq_shared::queue::RunCounts { done: 20, failed: 2, stopped: 1 };
        state.project_counts.insert(detail.name.clone(), history);
        let offline = state.jobs.iter().find(|job| job.is_active() && job.project == detail.name).unwrap();
        let (offline, machine) = (offline.id.clone(), offline.machine.clone().unwrap());
        state.machines.iter_mut().find(|m| m.id == machine).unwrap().online = false;

        let after = projects(&mut desk);
        let detail = after.selected.unwrap();
        let totals: Vec<_> = ["Running", "Queued", "Done", "Failed", "Stopped"].map(|l| count(&detail, l)).into();
        assert_eq!(totals, ["1", "12", "20", "2", "1"]);
        let choice = after.choices.iter().find(|c| c.name == detail.name).unwrap();
        assert_eq!(
            (choice.summary.as_str(), choice.issue.as_str()),
            ("FN · 1 running · 12 queued · 1 last seen", "2 failed")
        );
        assert_eq!(detail.runs.iter().find(|run| run.id == offline).unwrap().status, "Last seen");
        // A project without history still counts its shown rows.
        let unrecorded = after.choices.iter().find(|c| c.name == "layer-stack").unwrap();
        assert_eq!(unrecorded.issue, "1 failed");
        // The offline computer had two of the four running jobs.
        assert_eq!(desk.view().title, "2 running, 34 waiting - COMSOL runner");
    }

    #[test]
    fn a_lane_opens_only_its_settings_card_without_reconnecting() {
        let (mut desk, inbox) = example();
        let state = desk.state.as_mut().unwrap();
        let helper = state.machines.iter_mut().find(|machine| machine.address.is_some()).unwrap();
        let machine = helper.id.clone();
        let open = Intent::Queue(QueueIntent::OpenSettings { machine: machine.clone() });
        desk.act(open.clone());
        assert_eq!(desk.page, PageName::Settings);
        desk.act(Intent::Show { page: PageName::Queue });
        let helper = desk.state.as_mut().unwrap().machines.iter_mut().find(|m| m.id == machine).unwrap();
        helper.online = false;
        desk.act(open);
        let Some(Page::Settings(settings)) = desk.view().page else { panic!() };
        assert_eq!(settings.focus.as_ref(), Some(&machine));
        let card = settings.cards.iter().find(|c| c.id == machine).unwrap();
        assert!(card.helper.as_ref().is_some_and(|control| control.connect));
        assert!(inbox.try_recv().is_err());
        desk.act(Intent::Show { page: PageName::Queue });
        desk.act(Intent::Show { page: PageName::Settings });
        assert!(matches!(desk.view().page, Some(Page::Settings(view)) if view.focus.is_none()));
    }

    #[test]
    fn jobs_and_queen_restore_their_own_selection_without_toggling_a_shared_run() {
        let (mut desk, inbox) = example();
        let queen = |desk: &mut Desk| {
            desk.act(Intent::Show { page: PageName::Queue });
            let Some(Page::Queue(view)) = desk.view().page else { panic!() };
            view
        };
        desk.act(Intent::Show { page: PageName::Jobs });
        assert!(matches!(desk.view().page, Some(Page::Jobs(view)) if view.selected.is_some()));
        desk.take(inbox.try_recv().unwrap());
        let initial = queen(&mut desk);
        assert!(initial.active.iter().chain(&initial.rows).chain(&initial.finished).all(|r| r.preview.is_empty()));

        let id = "J143.4".to_string();
        desk.act(Intent::Queue(QueueIntent::Open { id: id.clone() }));
        desk.take(inbox.try_recv().unwrap());
        desk.act(Intent::Jobs(JobsIntent::Inspect { id: id.clone() }));
        let Some(Page::Jobs(view)) = desk.view().page else { panic!() };
        let selected = view.selected.unwrap();
        assert!(selected.preview.is_empty());
        assert_eq!(selected.detail.unwrap().controls.target.as_ref(), Some(&id));
        assert!(inbox.try_recv().is_err());
        desk.act(Intent::Jobs(JobsIntent::Inspect { id: "J144".into() }));
        desk.take(inbox.try_recv().unwrap());
        desk.act(Intent::Show { page: PageName::Settings });
        let restored = queen(&mut desk);
        let row = restored.rows.iter().find(|r| !r.preview.is_empty()).unwrap();
        assert_eq!(row.detail.as_ref().unwrap().controls.target.as_ref(), Some(&id));
        desk.take(inbox.try_recv().unwrap());
        desk.act(Intent::Queue(QueueIntent::Open { id: "J141".into() }));
        desk.act(Intent::Queue(QueueIntent::Find { text: "fan".into() }));
        assert_eq!(opened(&queen(&mut desk)).as_deref(), Some("J141"));
        desk.act(Intent::Show { page: PageName::Jobs });
        let Some(Page::Jobs(view)) = desk.view().page else { panic!() };
        assert_eq!(view.selected.unwrap().id, "J144");
        assert_eq!(opened(&queen(&mut desk)).as_deref(), Some("J141"));
    }

    #[test]
    fn a_concurrent_edit_conflict_is_visible_in_either_reply_order_and_keeps_the_newer_undo() {
        for conflict_first in [true, false] {
            let (mut desk, inbox) = example();
            let Some(Page::Queue(queue)) = desk.view().page else { panic!() };
            let edit = |desk: &mut Desk, index: usize| {
                let expected = queue.rows[index].controls.expected.clone();
                desk.act(Intent::Queue(QueueIntent::Edit { expected, value: queue::QueueEdit::Low }));
                let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
                question
            };
            let first = edit(&mut desk, 0);
            let second = edit(&mut desk, 1);
            let refusal = Answer::refused("The first job has started.");
            let success = Answer::done("Changed the second job.", Some(42));
            if conflict_first {
                desk.answered(first, refusal);
                assert!(desk.view().note.unwrap().bad);
                desk.answered(second, success);
            } else {
                desk.answered(second, success);
                desk.answered(first, refusal);
            }
            let note = desk.view().note.unwrap();
            assert!(note.bad && note.text.contains("first job has started") && note.text.contains("second job"));
            assert_eq!(note.undo.as_deref(), Some("42"));
            desk.expire(desk.notes[0].until);
            let note = desk.view().note.unwrap();
            assert!(!note.bad && note.text == "Changed the second job.");
            desk.act(Intent::Undo { number: note.undo.unwrap() });
            let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
            assert!(matches!(question.request, Request::Undo { number: 42, .. }));
        }
    }

    #[test]
    fn job_edit_conflicts_keep_the_selected_job_and_show_its_current_settings() {
        use crate::queue::QueueEdit;
        let (mut desk, inbox) = example();
        let id = "J145";
        desk.act(Intent::Jobs(JobsIntent::Inspect { id: id.into() }));
        desk.take(inbox.try_recv().unwrap());
        let Some(Page::Jobs(open)) = desk.view().page else { panic!() };
        let row = open.selected.unwrap();
        let controls = row.detail.unwrap().controls;
        assert_eq!(controls.expected, open.rows.iter().find(|row| row.picked).unwrap().expected);
        assert!(!controls.expected.is_empty());
        let state = desk.state.as_mut().unwrap();
        state.jobs.iter_mut().find(|job| job.id == id).unwrap().set.cores = Some(8);
        desk.act(Intent::Queue(QueueIntent::Edit {
            expected: controls.expected.clone(),
            value: QueueEdit::Cores { count: Some(2) },
        }));
        let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
        let message = "J145 now requests 8 cores. Review the current values and try again.";
        desk.answered(question, Answer::refused(message));
        let view = desk.view();
        let note = view.note.unwrap();
        assert!(note.bad && note.undo.is_none() && note.text == message);
        let Some(Page::Jobs(current)) = view.page else { panic!() };
        let selected = current.selected.unwrap();
        assert_eq!(selected.id, id);
        assert_eq!(selected.cores, "8");
        assert_ne!(selected.detail.unwrap().controls.expected, controls.expected);
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn jobs_opens_the_selected_run_and_filters_independently() {
        use crate::jobs::JobFilter;
        let (mut desk, _inbox) = example();
        desk.act(Intent::Queue(QueueIntent::Open { id: "J143.4".into() }));
        desk.act(Intent::Queue(QueueIntent::Find { text: "snap".into() }));
        desk.act(Intent::Show { page: PageName::Jobs });
        let Some(Page::Jobs(initial)) = desk.view().page else { panic!() };
        assert_eq!(initial.selected.unwrap().id, initial.rows[0].id);
        assert!(initial.rows.iter().any(|row| row.id == "J141"), "the Queen search must not hide Jobs rows");
        assert_eq!(initial.rows.iter().filter(|row| row.picked).count(), 1);

        desk.act(Intent::Jobs(JobsIntent::Inspect { id: "J143.4".into() }));
        let Some(Page::Jobs(open)) = desk.view().page else { panic!() };
        let row = open.selected.unwrap();
        assert_eq!(row.id, "J143");
        assert_eq!(row.detail.unwrap().controls.target.as_deref(), Some("J143.4"));
        desk.act(Intent::Jobs(JobsIntent::Filter { filter: JobFilter::Finished }));
        let Some(Page::Jobs(done)) = desk.view().page else { panic!() };
        assert!(done.selected.is_some());
        assert!(
            done.rows
                .iter()
                .all(|row| matches!(row.look, queue::Look::Done | queue::Look::Failed | queue::Look::Stopped))
        );
        desk.act(Intent::Jobs(JobsIntent::Find { text: "unlikely name".into() }));
        let Some(Page::Jobs(empty)) = desk.view().page else { panic!() };
        assert!(empty.rows.is_empty() && empty.selected.is_none());
        desk.act(Intent::Show { page: PageName::Queue });
        let Some(Page::Queue(queue)) = desk.view().page else { panic!() };
        assert_eq!(queue.find, "snap");
        assert_eq!(opened(&queue).as_deref(), Some("J143.4"));
        desk.act(Intent::Jobs(JobsIntent::Inspect { id: "J143.4".into() }));
        let Some(Page::Jobs(reset)) = desk.view().page else { panic!() };
        assert_eq!(reset.filter, JobFilter::All);
        assert_eq!(reset.selected.unwrap().id, "J143");
    }

    #[test]
    fn older_runs_do_not_replace_history_or_log_requests_and_arrive_after_a_tab_change() {
        let (mut desk, inbox) = example();
        let history = &mut desk.state.as_mut().unwrap().timeline;
        let older = history.runs.split_off(3);
        let data = serde_json::json!({"total": history.total, "runs": older});
        desk.act(Intent::Queue(QueueIntent::Open { id: "J143.4".into() }));
        desk.act(Intent::Queue(QueueIntent::AllEnded));
        desk.act(Intent::Queue(QueueIntent::OlderRuns));
        desk.act(Intent::Show { page: PageName::Settings });
        let log = inbox.try_recv().unwrap();
        let list = inbox.try_recv().unwrap();
        let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
        assert_eq!(question.request, comsolq_shared::queue::Request::Timeline { offset: 3 }.into());
        assert!(question.read());
        let report = Report { message: String::new(), data, code: 0, undo: None };
        desk.answered(question, Answer::Report(Box::new(report)));
        desk.take(list);
        desk.take(log);
        assert_eq!(desk.page, PageName::Settings);
        desk.act(Intent::Show { page: PageName::Queue });
        assert!(desk.view().note.is_none());
        let Some(Page::Queue(queue)) = desk.view().page else { panic!() };
        assert_eq!(queue.timeline.tracks.iter().map(|track| track.runs.len()).sum::<usize>(), older.len() + 3);
        assert!(queue.timeline.more.is_empty() && queue.more.is_empty());
        assert!(queue.rows.iter().any(|row| row.detail.is_some()));
    }

    #[test]
    fn a_late_log_reaches_its_own_page_and_a_pulse_does_not_read_it_again() {
        let (mut desk, inbox) = example();
        let id = "J143.4".to_string();
        desk.act(Intent::Queue(QueueIntent::Open { id: id.clone() }));
        let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
        desk.act(Intent::Show { page: PageName::Settings });
        let report = Report {
            message: "The log.".into(),
            data: serde_json::json!({"jobs": [{"id":id,"log":["Line from the engine."]}]}),
            code: 0,
            undo: None,
        };
        desk.answered(question, Answer::Report(Box::new(report)));
        assert!(desk.view().note.is_none());
        assert_eq!(desk.page, PageName::Settings);
        let mut state = desk.state.clone().unwrap();
        state.now += 2.0;
        desk.take(Event::State(state.clone()));
        assert!(inbox.try_recv().is_err());
        desk.act(Intent::Show { page: PageName::Queue });
        let Some(Page::Queue(queue)) = desk.view().page else { panic!() };
        let facts = queue.rows.iter().find_map(|row| row.detail.as_ref()).unwrap().facts.as_ref().unwrap();
        assert_eq!(facts.log, "Line from the engine.");
        state.jobs.iter_mut().find(|job| job.id == id).unwrap().stage = "Solving".into();
        desk.take(Event::State(state));
        assert!(matches!(inbox.try_recv(), Ok(Event::Answer(Question { page: PageName::Queue, .. }, _))));
    }

    #[test]
    fn only_a_changed_folder_replaces_the_pending_list_even_after_changing_tabs() {
        let (mut desk, inbox) = example();
        desk.act(Intent::Queue(QueueIntent::Files { job: "J142".into() }));
        let old = inbox.try_recv().unwrap();
        desk.act(Intent::Show { page: PageName::Queue });
        let mut state = desk.state.clone().unwrap();
        state.now += 2.0;
        desk.take(Event::State(state.clone()));
        let folder = state.folders.iter_mut().find(|folder| folder.id == "J142").unwrap();
        folder.sizes.logs += 1.0;
        desk.take(Event::State(state));
        assert!(inbox.try_recv().is_err());
        desk.take(old);
        let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
        assert_eq!(question.page, PageName::Files);
        let log = comsolq_shared::files::Inside {
            created_at: None,
            modified_at: None,
            category: comsolq_shared::files::Kind::Logs,
            name: "new.log".into(),
            mb: 1.0,
            unfetched: false,
        };
        desk.answered(question, Answer::Inside { folder: "J142".into(), files: vec![log] });
        assert_eq!(desk.page, PageName::Queue);
        desk.act(Intent::Show { page: PageName::Files });
        let Some(Page::Files(view)) = desk.view().page else { panic!() };
        let open = view.rows.iter().chain(&view.unfinished).find_map(|row| row.inside.as_ref()).unwrap();
        assert!(open.kinds.iter().flat_map(|kind| &kind.files).any(|file| file.name == "new.log"));
        assert!(desk.view().note.is_none());
    }

    #[test]
    fn cleaning_survives_a_short_note_and_undo_is_bound_to_the_shown_change() {
        let (mut desk, inbox) = example();
        let clean = desk.link.new_change();
        let later = desk.link.new_change();
        desk.post(PageName::Queue, later, Answer::done("Paused.", Some(23)), false);
        desk.post(PageName::Files, clean, Answer::done("Deleted 2 files.\nJ141/logs/a", Some(22)), true);
        desk.post(PageName::Queue, clean, Answer::refused("Late message."), false);
        assert_eq!(desk.view().note.unwrap().undo.as_deref(), Some("23"));
        desk.act(Intent::Undo { number: "22".into() });
        assert!(inbox.try_recv().is_err());
        let deadline = desk.notes[0].until;
        desk.expire(deadline - Duration::from_secs(1));
        let note = desk.view().note.unwrap();
        assert_eq!(note.text, "Deleted 2 files.");
        assert_eq!(note.undo.as_deref(), Some("22"));
        desk.act(Intent::Undo { number: "23".into() });
        assert!(inbox.try_recv().is_err());
        desk.act(Intent::Undo { number: "22".into() });
        let Event::Answer(question, _) = inbox.try_recv().unwrap() else { panic!() };
        assert_eq!(question.page, PageName::Files);
        assert_eq!(question.request, Request::Undo { number: 22, context: Context::owner() });
        assert!(desk.view().note.is_none());
        let another = desk.link.new_change();
        desk.post(PageName::Files, another, Answer::done("Deleted 1 file.", Some(24)), true);
        desk.expire(Instant::now() + Duration::from_secs(600));
        assert!(desk.view().note.is_none());
    }
}
