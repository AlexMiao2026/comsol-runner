//! The same queue through the command and the window, with replay in place of COMSOL.
//! tools/check.py builds the three programs before running this test.

use comsolq_pages::files::{FilesIntent, FilesView, Order};
use comsolq_pages::queue::{Look, QueueEdit, QueueIntent, QueueView};
use comsolq_pages::settings::{Limit, SettingsIntent};
use comsolq_pages::{Intent, Page, PageName, Screen, Source, View, Window};
use serde_json::Value;
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use std::{env, fs};

const UPDATE: Duration = Duration::from_secs(3);

struct Replay {
    root: PathBuf,
    engine: Option<Child>,
}

impl Replay {
    fn start() -> Self {
        let programs = PathBuf::from(env::var_os("COMSOLQ_TEST_BIN_DIR").expect("Set COMSOLQ_TEST_BIN_DIR."));
        let replay = PathBuf::from(env::var_os("COMSOLQ_REPLAY").expect("Set COMSOLQ_REPLAY."));
        assert!(programs.is_absolute() && replay.is_absolute());
        assert_eq!(replay.file_name().unwrap(), format!("replay{EXE_SUFFIX}").as_str());
        let temp = env::temp_dir().canonicalize().unwrap();
        let root = temp.join(format!("cq-live-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        assert_eq!(root.canonicalize().unwrap(), root);
        let mut run = Self { root, engine: None };
        for name in ["comsolq-engine", "comsolq"] {
            let file = format!("{name}{EXE_SUFFIX}");
            fs::copy(programs.join(&file), run.root.join(file)).unwrap();
        }
        fs::copy(replay, run.root.join(format!("replay{EXE_SUFFIX}"))).unwrap();
        fs::create_dir(run.home()).unwrap();
        let project = run.root.join("fan-noise");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("AGENTS.md"), "").unwrap();
        let script = include_str!("../../../docs/agents/TipSweep.java");
        fs::write(project.join("TipSweep.java"), format!("//REPLAY slow\n{script}")).unwrap();
        run.engine = Some(run.command("comsolq-engine").spawn().unwrap());
        run
    }

    fn home(&self) -> PathBuf {
        self.root.join("q")
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(self.root.join(format!("{program}{EXE_SUFFIX}")));
        command.current_dir(self.root.join("fan-noise")).stdin(Stdio::null()).env_clear();
        for key in ["SystemRoot", "WINDIR"] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
        for key in ["HOME", "USERPROFILE", "TMP", "TEMP", "TMPDIR"] {
            command.env(key, &self.root);
        }
        command.env("COMSOLQ_HOME", self.home()).env("COMSOLQ_REPLAY", self.root.join(format!("replay{EXE_SUFFIX}")));
        command
    }

    #[track_caller]
    fn ask(&self, words: &[&str]) -> Value {
        let output = self.command("comsolq").args(words).arg("--json").output().unwrap();
        assert!(output.status.success(), "{words:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn stop(mut self) {
        self.ask(&["engine", "stop"]);
        assert!(self.engine.take().unwrap().wait().unwrap().success());
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if let Some(mut engine) = self.engine.take() {
            let _ = self.command("comsolq").args(["stop", "--mine", "--kill"]).output();
            let _ = self.command("comsolq").args(["wait", "J1", "--for", "6s"]).output();
            let _ = engine.kill();
            let _ = engine.wait();
        }
        if self.root.canonicalize().as_ref().ok() == Some(&self.root)
            && self.root.parent() == env::temp_dir().canonicalize().ok().as_deref()
            && let Err(error) = fs::remove_dir_all(&self.root)
        {
            assert!(std::thread::panicking(), "Cannot remove the test folder: {error}");
        }
    }
}

struct Display(Sender<View>);

impl Screen for Display {
    fn show(&self, view: View) {
        let _ = self.0.send(view);
    }
}

struct Live {
    window: Window,
    views: Receiver<View>,
}

impl Live {
    fn open(home: PathBuf) -> Self {
        let (sender, views) = mpsc::channel();
        let window = Window::open(Source::Engine { home }, Display(sender));
        Self { window, views }
    }

    #[track_caller]
    fn until_view<T>(&self, start: Instant, limit: Duration, read: impl Fn(&View) -> Option<T>) -> T {
        loop {
            let remaining = limit.checked_sub(start.elapsed()).expect("The page took too long.");
            let view = self.views.recv_timeout(remaining).expect("Expected another view.");
            assert!(!view.example);
            if let Some(value) = read(&view) {
                return value;
            }
        }
    }

    #[track_caller]
    fn until<T>(&self, start: Instant, limit: Duration, read: impl Fn(&Page, Option<&str>) -> Option<T>) -> T {
        self.until_view(start, limit, |view| {
            if let Some(note) = &view.note {
                assert!(!note.bad, "{}", note.text);
            }
            read(view.page.as_ref()?, view.note.as_ref().and_then(|n| n.undo.as_deref()))
        })
    }

    #[track_caller]
    fn queue(&self, start: Instant, ready: impl Fn(&QueueView) -> bool) {
        self.until(start, UPDATE, |page, _| match page {
            Page::Queue(q) if ready(q) => Some(()),
            _ => None,
        });
    }

    #[track_caller]
    fn files<T>(&self, start: Instant, read: impl Fn(&FilesView, Option<&str>) -> Option<T>) -> T {
        self.until(start, UPDATE, |page, undo| match page {
            Page::Files(f) => {
                assert!(f.cleaning.error.is_empty(), "{}", f.cleaning.error);
                read(f, undo)
            }
            _ => None,
        })
    }

    fn send(&self, intent: Intent) -> Instant {
        let start = Instant::now();
        self.window.send(intent);
        start
    }

    fn close(self) {
        drop(self.window);
        let start = Instant::now();
        loop {
            match self.views.recv_timeout(UPDATE.saturating_sub(start.elapsed())) {
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => panic!("The window stayed open."),
            }
        }
    }
}

fn edit_queue(run: &Replay, live: &Live) {
    let start = live.send(Intent::Queue(QueueIntent::Pause { paused: true }));
    live.queue(start, |q| q.paused);
    assert_eq!(run.ask(&["list"])["paused"], true);
    assert!(start.elapsed() < UPDATE);

    for (length, count) in [("length=60[mm]", 1), ("length=70[mm]", 2)] {
        let start = Instant::now();
        run.ask(&["submit", "TipSweep.java", length, "--cores", "1", "--memory", "2", "--gpu", "off"]);
        live.queue(start, |q| q.rows.len() == count && q.rows.iter().all(|r| r.look == Look::Waiting));
    }
    let start = live.send(Intent::Queue(QueueIntent::TickAll { ticked: true }));
    let expected = live.until(start, UPDATE, |page, _| {
        let Page::Queue(q) = page else { return None };
        let bulk = q.bulk.as_ref()?;
        q.rows.iter().all(|r| r.ticked == Some(true)).then(|| bulk.controls.expected.clone())
    });
    let start = live.send(Intent::Queue(QueueIntent::Edit { expected, value: QueueEdit::High }));
    live.queue(start, |q| q.rows.len() == 2 && q.rows.iter().all(|r| r.priority == "High"));
    let list = run.ask(&["list"]);
    assert_eq!(list["jobs"][0]["priority"], "high");
    assert_eq!(list["jobs"][1]["priority"], "high");
    assert!(start.elapsed() < UPDATE);

    live.send(Intent::Queue(QueueIntent::TickAll { ticked: false }));
    let start = live.send(Intent::Queue(QueueIntent::DragRow { id: "J2".into(), anchor: "J1".into(), after: false }));
    live.queue(start, |q| {
        q.preview.as_ref().is_some_and(|p| {
            assert!(!p.bad, "{}", p.text);
            p.ready
        })
    });
    let jobs = &run.ask(&["list"])["jobs"];
    assert!(order(jobs, "J1") < order(jobs, "J2"));
    let start = live.send(Intent::Queue(QueueIntent::Drop));
    live.queue(start, |q| q.preview.is_none() && q.rows[0].id == "J2");
    let jobs = &run.ask(&["list"])["jobs"];
    assert!(order(jobs, "J2") < order(jobs, "J1"));
    assert!(start.elapsed() < UPDATE);
}

fn order(jobs: &Value, id: &str) -> i64 {
    jobs.as_array().unwrap().iter().find(|j| j["id"] == id).unwrap()["order"].as_i64().unwrap()
}

fn settings(run: &Replay, live: &Live) {
    let start = live.send(Intent::Show { page: PageName::Settings });
    let (machine, gauge, previous) = live.until(start, UPDATE, |page, undo| {
        let Page::Settings(settings) = page else { return None };
        let card = &settings.cards[0];
        let gauge = card.gauges.iter().find(|g| g.value > 1).unwrap();
        Some((card.id.clone(), gauge.clone(), undo?.to_owned()))
    });
    let start = live.send(Intent::Settings(SettingsIntent::Limit { machine, limit: gauge.limit, value: 1 }));
    let number = live.until(start, UPDATE, |page, undo| {
        let Page::Settings(settings) = page else { return None };
        let changed = settings.cards[0].gauges.iter().any(|g| g.limit == gauge.limit && g.value == 1);
        let number = undo?;
        (changed && number != previous).then(|| number.to_owned())
    });
    let field = match gauge.limit {
        Limit::Cores => "coreLimit",
        Limit::Memory => "memoryLimit",
        Limit::MemoryHold => "memoryHoldPercent",
        Limit::MemoryFreeze => "memoryFreezePercent",
        Limit::MemoryStop => "memoryStopPercent",
    };
    assert_eq!(run.ask(&["machine"])["machines"][0][field], 1);
    assert!(start.elapsed() < UPDATE);

    // The window's undo still belongs to the limit after a more recent command.
    run.ask(&["pause", "J2"]);
    let start = live.send(Intent::Undo { number });
    live.until(start, UPDATE, |page, undo| match page {
        Page::Settings(s)
            if undo.is_none() && s.cards[0].gauges.iter().any(|g| g.limit == gauge.limit && g.value == gauge.value) =>
        {
            Some(())
        }
        _ => None,
    });
    assert_eq!(run.ask(&["machine"])["machines"][0][field], gauge.value);
    assert!(start.elapsed() < UPDATE);
    let start = live.send(Intent::Show { page: PageName::Queue });
    live.queue(start, |q| q.rows.iter().any(|r| r.id == "J2" && r.look == Look::Paused));
}

fn results(files: &FilesView) -> Option<Vec<&str>> {
    let inside = files.rows.iter().find(|r| r.id == "J1")?.inside.as_ref()?;
    if !inside.message.is_empty() {
        return None;
    }
    let column = files.columns.iter().position(|c| c.order == Order::Results)?;
    Some(inside.kinds[column].files.iter().map(|f| f.name.as_str()).collect())
}

fn clean(run: &Replay, live: &Live) {
    let start = live.send(Intent::Queue(QueueIntent::Files { job: "J1".into() }));
    live.files(start, |f, _| results(f)?.contains(&"tip.csv").then_some(()));
    let csv = run.home().join("jobs/J1/results/tip.csv");
    let bytes = fs::read(&csv).unwrap();
    live.send(Intent::Files(FilesIntent::Tick { folder: "J1".into(), picked: true }));
    let start = live.send(Intent::Files(FilesIntent::Kind { order: Order::Results, picked: true }));
    live.files(start, |f, _| (!f.cleaning.warning.is_empty() && !f.cleaning.unfetched).then_some(()));
    live.send(Intent::Files(FilesIntent::Unfetched { include: true }));
    let start = live.send(Intent::Files(FilesIntent::Preview));
    let confirmation = live.files(start, |f, _| {
        let preview = f.cleaning.preview.as_ref()?;
        assert_eq!(preview.files.len(), 2);
        assert!(preview.files.iter().any(|p| p.ends_with("tip.csv")));
        preview.confirmation.clone()
    });
    assert_eq!(fs::read(&csv).unwrap(), bytes);
    let start = live.send(Intent::Files(FilesIntent::Delete { confirmation }));
    let number = live.files(start, |f, undo| results(f)?.is_empty().then_some(undo?.to_owned()));
    assert!(!csv.try_exists().unwrap());
    assert!(!has_tip(&run.ask(&["files", "J1"])));
    assert!(start.elapsed() < UPDATE);
    let start = live.send(Intent::Undo { number });
    live.files(start, |f, _| results(f)?.contains(&"tip.csv").then_some(()));
    assert!(has_tip(&run.ask(&["files", "J1"])));
    assert_eq!(fs::read(&csv).unwrap(), bytes);
    assert!(start.elapsed() < UPDATE);
}

fn has_tip(reply: &Value) -> bool {
    reply["files"].as_array().unwrap().iter().any(|f| f["name"] == "tip.csv")
}

fn edit_waiting_batch(run: &Replay, live: &Live) {
    run.ask(&["pause"]);
    run.ask(&["stop", "J2", "--waiting-only"]);
    let start = live.send(Intent::Show { page: PageName::Queue });
    live.queue(start, |q| q.paused);

    const RUNS: u32 = 300;
    let lengths = (101..101 + RUNS).map(|n| format!("{n}[mm]")).collect::<Vec<_>>().join(",");
    let each = format!("length={lengths}");
    let reply = run.ask(&["submit", "TipSweep.java", "--each", &each, "--cores", "1", "--memory", "2", "--gpu", "off"]);
    let batch = reply["data"]["id"].as_str().unwrap();
    assert_eq!(reply["data"]["jobs"].as_array().unwrap().len(), RUNS as usize);
    let waiting = |q: &QueueView, priority: &str| {
        q.paused
            && q.counts.iter().any(|c| c.look == Look::Waiting && c.jobs == u64::from(RUNS))
            && q.rows.iter().any(|r| r.id == batch && r.look == Look::Waiting && r.priority == priority)
    };
    let original = live.until(Instant::now(), UPDATE, |page, _| {
        let Page::Queue(q) = page else { return None };
        let row = q.rows.iter().find(|r| r.id == batch)?;
        waiting(q, "Mid").then(|| row.controls.expected.clone())
    });

    let start = Instant::now();
    run.ask(&["set", batch, "--priority", "high"]);
    live.queue(start, |q| waiting(q, "High"));
    assert!(start.elapsed() < UPDATE);

    // Submit what the menu held before the command. Only a deliberate retry can use the fresh view.
    let edit = |expected| Intent::Queue(QueueIntent::Edit { expected, value: QueueEdit::Low });
    let start = live.send(edit(original));
    let fresh = live.until_view(start, UPDATE, |view| {
        let note = view.note.as_ref().filter(|note| note.bad)?;
        assert!(note.text.contains(batch) && note.text.to_lowercase().contains("high"), "{}", note.text);
        assert!(note.undo.is_none());
        let Page::Queue(q) = view.page.as_ref()? else { return None };
        assert!(waiting(q, "High"));
        Some(q.rows.iter().find(|r| r.id == batch)?.controls.expected.clone())
    });
    let start = live.send(edit(fresh));
    live.until_view(start, UPDATE, |view| {
        let Page::Queue(q) = view.page.as_ref()? else { return None };
        (waiting(q, "Low") && view.note.as_ref()?.undo.is_some()).then_some(())
    });
}

#[test]
#[ignore = "requires the built CLI, engine and replay, run by tools/check.py"]
fn commands_and_the_live_window_share_one_queue() {
    let run = Replay::start();
    let live = Live::open(run.home());
    live.until(Instant::now(), Duration::from_secs(10), |page, _| match page {
        Page::Queue(q) if q.rows.is_empty() && !q.paused => Some(()),
        _ => None,
    });
    let machines = run.ask(&["machine"]);
    let folder = Path::new(machines["machines"][0]["folder"].as_str().unwrap());
    assert_eq!(folder, run.home().join("jobs"));
    assert!(machines["machines"][0]["diskTotal"].as_f64().unwrap() > 0.0);
    edit_queue(&run, &live);
    settings(&run, &live);

    let start = Instant::now();
    run.ask(&["resume"]);
    live.queue(start, |q| !q.paused);
    let running = |q: &QueueView| {
        q.rows.iter().all(|r| r.id != "J1")
            && q.active.iter().any(|r| r.id == "J1" && r.look == Look::Running && r.started != "—" && r.ended == "—")
            && q.schedule
                .lanes
                .iter()
                .flat_map(|lane| &lane.clips)
                .any(|clip| clip.job == "J1" && clip.look == Look::Running)
    };
    live.until(Instant::now(), Duration::from_secs(15), |page, _| match page {
        Page::Queue(q) if running(q) => Some(()),
        _ => None,
    });
    live.close();
    assert_eq!(run.ask(&["show", "J1"])["data"]["jobs"][0]["state"], "running");
    let start = Instant::now();
    let live = Live::open(run.home());
    live.queue(start, running);
    let start = live.send(Intent::Queue(QueueIntent::Open { id: "J1".into() }));
    live.queue(start, |q| {
        q.selected.as_ref().is_some_and(|r| r.id == "J1" && r.look == Look::Running && r.detail.is_some())
    });
    run.ask(&["wait", "J1", "--for", "15s"]);
    live.queue(Instant::now(), |q| {
        q.rows.iter().all(|r| r.id != "J1")
            && q.active.iter().all(|r| r.id != "J1")
            && q.selected.is_none()
            && q.finished.iter().any(|r| r.id == "J1" && r.look == Look::Done && r.detail.is_some())
            && q.timeline.tracks.iter().flat_map(|track| &track.runs).any(|card| {
                card.title.starts_with("J1 · ") && card.look == Look::Done && card.detail.contains("Replay")
            })
    });
    clean(&run, &live);
    edit_waiting_batch(&run, &live);
    live.close();
    visible_history(&run);
    run.stop();
}

// Reopen after a burst. The window must fetch its own range through the real command link.
fn visible_history(run: &Replay) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let runs: Vec<_> = (0..617)
        .map(|i| {
            let end = now - if i == 616 { 1_800_000 } else { (i + 1) * 1000 };
            serde_json::json!({
                "source":"", "id":format!("J{}",i+1), "name":"Fan cover", "project":"fan-noise",
                "machine":"lab", "machineName":"Archive", "cores":1, "machineCores":8,
                "startMs":end-750, "endMs":end, "state":"done", "replay":true
            })
        })
        .collect();
    let data = serde_json::json!({"total":runs.len(),"runs":runs});
    fs::write(run.root.join("fan-noise/history.json"), data.to_string()).unwrap();
    run.ask(&["timeline", "import", "history.json", "--source", "Imported", "--as", "owner"]);
    let live = Live::open(run.home());
    for (minutes, expected) in [(15, 616), (60, 617), (15, 616)] {
        let start = live.send(Intent::Queue(QueueIntent::Span { minutes }));
        live.until(start, Duration::from_secs(15), |page, _| match page {
            Page::Queue(q)
                if q.schedule.lanes.iter().any(|lane| lane.name == "Archive" && lane.clips.len() == expected) =>
            {
                Some(())
            }
            _ => None,
        });
    }
    live.close();
}
