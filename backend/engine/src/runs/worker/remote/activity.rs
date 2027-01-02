//! Startup is local to the queue and never advances the helper's journal cursor.
use super::tails::Tails;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub struct Activity {
    pub logs: Tails,
    startup: Arc<Mutex<Option<Startup>>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Phase {
    Inputs,
    Connect,
    Check,
    Upload,
    Launch,
    Running,
}

struct Startup {
    phase: Phase,
    since: Instant,
    elapsed: [Duration; 5],
    uploaded: u64,
    total: u64,
    reused: u64,
    payload: u64,
}

impl Activity {
    pub fn prepare(&self) {
        *self.startup.lock().unwrap() = Some(Startup {
            phase: Phase::Inputs,
            since: Instant::now(),
            elapsed: Default::default(),
            uploaded: 0,
            total: 0,
            reused: 0,
            payload: 0,
        });
    }

    pub(super) fn enter(&self, phase: Phase) {
        let mut state = self.startup.lock().unwrap();
        if let Some(s) = state.as_mut()
            && s.phase != Phase::Running
            && s.phase != phase
        {
            let now = Instant::now();
            s.elapsed[s.phase as usize] += now.duration_since(s.since);
            s.since = now;
            s.phase = phase;
        }
    }

    pub(super) fn upload(&self, sent: u64, total: u64, reused: u64, payload: u64) {
        self.enter(Phase::Upload);
        if let Some(s) = self.startup.lock().unwrap().as_mut() {
            s.uploaded = sent;
            s.total = total;
            s.reused = reused;
            s.payload += payload;
        }
    }

    pub fn started(&self) {
        self.enter(Phase::Running);
    }

    pub fn label(&self, python: bool) -> Option<String> {
        let state = self.startup.lock().unwrap();
        let s = state.as_ref()?;
        Some(match s.phase {
            Phase::Inputs => "Preparing inputs".into(),
            Phase::Connect => "Connecting".into(),
            Phase::Check => "Checking inputs".into(),
            Phase::Upload if s.uploaded >= s.total => "Verifying inputs".into(),
            Phase::Upload => format!("Uploading {}%", u128::from(s.uploaded) * 100 / u128::from(s.total)),
            Phase::Launch if python => "Starting Python".into(),
            Phase::Launch => "Starting COMSOL".into(),
            Phase::Running => return None,
        })
    }

    pub fn summary(&self) -> Option<String> {
        let state = self.startup.lock().unwrap();
        let s = state.as_ref()?;
        if s.phase != Phase::Running {
            return None;
        }
        let [inputs, connect, check, upload, launch] = s.elapsed.map(|t| t.as_millis());
        Some(format!(
            "Startup took {inputs} ms preparing inputs, {connect} ms connecting, {check} ms checking inputs, {upload} ms uploading and {launch} ms waiting for process confirmation. {} input bytes, {} reused, {} payload bytes acknowledged.",
            s.total, s.reused, s.payload
        ))
    }
}

#[test]
fn upload_and_launch_are_separate_from_solver_progress() {
    let a = Activity::default();
    a.prepare();
    assert_eq!(a.label(false).as_deref(), Some("Preparing inputs"));
    a.enter(Phase::Connect);
    assert_eq!(a.label(false).as_deref(), Some("Connecting"));
    a.enter(Phase::Check);
    a.upload(50, 100, 20, 17);
    assert_eq!(a.label(false).as_deref(), Some("Uploading 50%"));
    a.upload(100, 100, 20, 30);
    assert_eq!(a.label(false).as_deref(), Some("Verifying inputs"));
    a.enter(Phase::Launch);
    assert_eq!(a.label(true).as_deref(), Some("Starting Python"));
    assert_eq!(a.label(false).as_deref(), Some("Starting COMSOL"));
    a.started();
    a.enter(Phase::Connect);
    assert!(a.label(false).is_none());
    assert!(a.summary().unwrap().contains("100 input bytes, 20 reused, 47 payload bytes"));
}
