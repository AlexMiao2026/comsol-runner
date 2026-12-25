//! The real program, reached the way the command and the windows reach it.

use comsolq_shared::connection::{Connection, PULSE, ask};
use comsolq_shared::settings::Change;
use comsolq_shared::{Answer, Call, Request, State, queue, settings, work::Context};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use std::{fs, thread};

struct Engine {
    home: PathBuf,
    program: Child,
}

impl Engine {
    fn start(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("comsolq-{}-{name}", std::process::id()));
        Self { program: run(&home), home }
    }

    fn ask(&self, request: impl Into<Request>) -> Answer {
        ask(&self.home, &call(request)).unwrap()
    }

    fn state(&self) -> State {
        let Answer::State(state) = self.ask(Request::State) else { panic!("no state") };
        *state
    }

    fn quit(&mut self) {
        assert!(matches!(self.ask(Request::Quit), Answer::Done { .. }));
        assert!(self.program.wait().unwrap().success());
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn run(home: &Path) -> Child {
    let program = Command::new(env!("CARGO_BIN_EXE_comsolq-engine")).env("COMSOLQ_HOME", home).spawn().unwrap();
    let from = Instant::now();
    while Connection::open(home).is_err() {
        assert!(from.elapsed() < Duration::from_secs(10), "the engine does not answer");
        thread::sleep(Duration::from_millis(20));
    }
    program
}

fn call(request: impl Into<Request>) -> Call {
    Call { who: "Codex".into(), command: None, request: request.into() }
}

#[test]
fn what_was_changed_is_still_there_after_a_restart() {
    let mut engine = Engine::start("restart");
    let id = engine.state().machines[0].id.clone();
    engine.ask(queue::Request::Pause { paused: true });
    let limit = settings::Request::Change { machine: id, change: Change { core_limit: Some(1), ..Change::default() } };
    let Answer::Done { undo: Some(number), .. } = engine.ask(limit) else { panic!("not done") };

    engine.quit();
    engine.program = run(&engine.home);
    let state = engine.state();
    assert!(state.paused);
    assert_eq!(state.machines[0].core_limit, 1);

    assert!(matches!(engine.ask(Request::Undo { number, context: Context::owner() }), Answer::Done { .. }));
    assert_eq!(engine.state().machines[0].core_limit, state.machines[0].cores);
    engine.quit();
}

#[test]
fn a_window_hears_of_every_change_and_of_none() {
    let mut engine = Engine::start("watch");
    let mut window = Connection::open(&engine.home).unwrap();
    window.send(&call(Request::Watch)).unwrap();
    let mut next = || match window.receive::<Answer>().unwrap() {
        Some(Answer::State(state)) => state,
        other => panic!("{other:?} is no state"),
    };
    assert!(!next().paused, "the first one comes at once");
    engine.ask(queue::Request::Pause { paused: true });
    let from = Instant::now();
    while !next().paused {}
    assert!(from.elapsed() < Duration::from_secs(1), "the change came after {:?}", from.elapsed());
    let from = Instant::now();
    assert!(matches!(window.receive::<Answer>().unwrap(), Some(Answer::Pulse(_) | Answer::State(_))));
    assert!(from.elapsed() < PULSE + Duration::from_secs(1), "nothing was said for {:?}", from.elapsed());
    engine.quit();
}

#[test]
fn a_second_engine_ends_at_once() {
    let mut engine = Engine::start("second");
    let second = Command::new(env!("CARGO_BIN_EXE_comsolq-engine")).env("COMSOLQ_HOME", &engine.home).status().unwrap();
    assert!(!second.success());
    assert!(fs::read_to_string(engine.home.join("engine.log")).unwrap().contains("The engine is already running."));
    engine.quit();
}
