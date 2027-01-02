use crate::example::Example;
use crate::window::{Event, PageName};
use comsolq_shared::connection::{self, Connection, SILENCE, Unreachable};
use comsolq_shared::{Answer, Call, OWNER, Request, queue, starting, work::Action};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

const AGAIN_AFTER: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The engine that works in this folder.
    Engine { home: PathBuf },
    /// Preview the pages without an engine.
    Example,
}

enum Backend {
    Engine(PathBuf),
    Example(Box<Example>),
}

pub(crate) struct Question {
    pub page: PageName,
    pub request: Request,
    pub change: u64,
}

impl Question {
    pub fn read(&self) -> bool {
        reading(&self.request).is_some()
    }

    pub fn edit_error<'a>(&self, answer: &'a Answer) -> Option<&'a str> {
        if !matches!(&self.request, Request::Work(work) if matches!(work.action, Action::GuardedSet { .. })) {
            return None;
        }
        match answer {
            Answer::Refused { message } => Some(message),
            Answer::Report(report) if report.code != 0 => Some(&report.message),
            _ => None,
        }
    }
}

/// Reads update separate parts of a page. A new log must not displace an answer about history.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Read {
    Log,
    History,
    Timeline,
    Chart,
    Drag,
    Inside(String),
    Index,
    Cleaning,
}

fn reading(request: &Request) -> Option<Read> {
    match request {
        Request::Files(comsolq_shared::files::Request::Inside { folder }) => Some(Read::Inside(folder.clone())),
        Request::Files(comsolq_shared::files::Request::Index { .. }) => Some(Read::Index),
        Request::Queue(queue::Request::Timeline { .. }) => Some(Read::Timeline),
        Request::Queue(queue::Request::TimelinePeriods | queue::Request::TimelineRange { .. }) => Some(Read::Chart),
        Request::Work(work) => match work.action {
            Action::Show { .. } => Some(Read::Log),
            Action::History { .. } => Some(Read::History),
            Action::Move { .. } if work.context.dry_run => Some(Read::Drag),
            Action::Clean { .. } if work.context.dry_run => Some(Read::Cleaning),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) struct Link {
    backend: Backend,
    news: Sender<Event>,
    /// Each entry represents one outstanding read, with at most one newer request waiting behind it.
    pending: HashMap<Read, Option<Question>>,
    change: u64,
}

impl Link {
    pub fn new(source: Source, news: Sender<Event>) -> Self {
        let backend = match source {
            Source::Engine { home } => {
                let (there, told) = (home.clone(), news.clone());
                thread::spawn(move || watch(&there, &told));
                Backend::Engine(home)
            }
            Source::Example => {
                let example = Box::new(Example::load());
                let _ = news.send(Event::State(Box::new(example.state.clone())));
                Backend::Example(example)
            }
        };
        Self { backend, news, pending: HashMap::new(), change: 0 }
    }

    pub fn is_example(&self) -> bool {
        self.home().is_none()
    }

    pub fn home(&self) -> Option<&Path> {
        match &self.backend {
            Backend::Engine(home) => Some(home),
            Backend::Example(_) => None,
        }
    }

    pub fn new_change(&mut self) -> u64 {
        self.change += 1;
        self.change
    }

    pub fn latest(&self, change: u64) -> bool {
        self.change == change
    }

    /// Never coalesce changes. Only the last pointer position matters during a long preview.
    pub fn ask(&mut self, page: PageName, request: Request) {
        let mut question = Question { page, request, change: self.change };
        if let Some(read) = reading(&question.request) {
            if let Some(next) = self.pending.get_mut(&read) {
                *next = Some(question);
                return;
            }
            self.pending.insert(read, None);
        } else {
            question.change = self.new_change();
        }
        self.send(question);
    }

    /// Do not deliver an old read, even if an intervening change produced the very same request again.
    pub fn finished(&mut self, question: &Question) -> bool {
        if let Some(read) = reading(&question.request) {
            if let Some(next) = self.pending.get_mut(&read).and_then(Option::take) {
                self.send(next);
                return false;
            }
            self.pending.remove(&read);
        }
        true
    }

    fn send(&self, question: Question) {
        let news = self.news.clone();
        match &self.backend {
            Backend::Example(example) => {
                let answer = example.answer(&question.request);
                let _ = news.send(Event::Answer(question, answer));
            }
            Backend::Engine(home) => {
                let home = home.clone();
                thread::spawn(move || {
                    let call = call(question.request);
                    let answer =
                        connection::ask(&home, &call).unwrap_or_else(|error| Answer::refused(error.to_string()));
                    let _ = news.send(Event::Answer(Question { request: call.request, ..question }, answer));
                });
            }
        }
    }

    pub fn start_engine(&mut self) {
        let change = self.new_change();
        if let Backend::Engine(home) = &self.backend {
            let (home, news) = (home.clone(), self.news.clone());
            thread::spawn(move || {
                let _ = news.send(Event::Started(change, starting::start(&home)));
            });
        }
    }
}

fn call(request: Request) -> Call {
    Call { who: OWNER.into(), command: None, request }
}

/// Tells every new state, and what is wrong when none comes. Ends with the window.
fn watch(home: &Path, news: &Sender<Event>) {
    while let Err(error) = follow(home, news) {
        if news.send(Event::Lost(error)).is_err() {
            return;
        }
        thread::sleep(AGAIN_AFTER);
    }
}

/// Returns without an error when the window is closed.
fn follow(home: &Path, news: &Sender<Event>) -> Result<(), Unreachable> {
    let mut engine = Connection::open(home)?;
    engine.wait_at_most(Some(SILENCE))?;
    engine.send(&call(Request::Watch))?;
    while let Some(answer) = engine.receive()? {
        let event = match answer {
            Answer::State(state) => Event::State(state),
            Answer::Pulse(update) => Event::Pulse(update),
            _ => return Err(Unreachable::NotRunning),
        };
        if news.send(event).is_err() {
            return Ok(());
        }
    }
    Err(Unreachable::NotRunning)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::owner_work;
    use comsolq_shared::work::Place;
    use std::sync::mpsc;

    fn reorder(anchor: u32, preview: bool) -> Request {
        owner_work(
            Action::Move {
                jobs: vec!["J141".into()],
                place: Place::Before(format!("J{anchor}")),
                priority: None,
                expected: None,
                machine: None,
            },
            preview,
        )
    }

    #[test]
    fn only_the_latest_drag_position_waits_and_no_change_is_lost() {
        let (news, inbox) = mpsc::channel();
        let mut link = Link::new(Source::Example, news);
        assert!(matches!(inbox.try_recv(), Ok(Event::State(_))));
        for anchor in 1..=100 {
            link.ask(PageName::Queue, reorder(anchor, true));
        }
        link.ask(PageName::Queue, reorder(3, false));
        link.ask(PageName::Queue, reorder(4, false));
        let question = || {
            let Event::Answer(question, Answer::Refused { .. }) = inbox.try_recv().unwrap() else {
                panic!("the example cannot edit jobs")
            };
            question
        };
        let first = question();
        assert_eq!(first.request, reorder(1, true));
        let a = question();
        let b = question();
        assert_eq!((a.request, b.request), (reorder(3, false), reorder(4, false)));
        assert!(!link.latest(a.change) && link.latest(b.change));
        assert!(inbox.try_recv().is_err());
        assert!(!link.finished(&first));
        let last = question();
        assert_eq!(last.request, reorder(100, true));
        assert!(link.finished(&last));
        assert!(link.pending.is_empty());
        assert!(inbox.try_recv().is_err());
    }

    #[test]
    fn a_new_log_for_the_same_job_supersedes_a_read_but_not_history() {
        let (news, inbox) = mpsc::channel();
        let mut link = Link::new(Source::Example, news);
        assert!(matches!(inbox.try_recv(), Ok(Event::State(_))));
        let show = owner_work(Action::Show { jobs: vec!["J143.4".into()], lines: Some(80), follow: false }, false);
        let history = owner_work(
            Action::History { before: None, last_seconds: None, project: None, state: None, search: None },
            false,
        );
        for request in [&show, &history, &show] {
            link.ask(PageName::Queue, request.clone());
        }
        for (expected, latest) in [(&show, false), (&history, true), (&show, true)] {
            let Event::Answer(question, Answer::Report(report)) = inbox.try_recv().unwrap() else {
                panic!("expected a read")
            };
            assert_eq!(question.request, *expected);
            assert_eq!(report.code, 0);
            assert_eq!(link.finished(&question), latest);
            let Request::Work(work) = question.request else { panic!() };
            assert_eq!(work.context, comsolq_shared::work::Context::owner());
        }
        assert!(link.pending.is_empty());
    }
}
