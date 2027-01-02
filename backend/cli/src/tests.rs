//! Requests are checked at the local socket, without a database or a solver.

use super::*;
use comsolq_shared::connection::Listener;
use comsolq_shared::files::Kind;
use comsolq_shared::queue::{Gpu, Priority};
use comsolq_shared::work::{Action, Choice, Measure, ModelKind, Place, Report, Tell};
use comsolq_shared::{Answer, Call, Request};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use std::{env, fs, thread};

fn args(line: &str) -> Args {
    Args::new(line.split_whitespace().map(Into::into).collect())
}

fn parse_submit(args: Args) -> Result<Action, Failure> {
    queue::submission(".", args).map(Action::Submit)
}

#[test]
fn retry_limits_accept_zero_and_reject_invalid_numbers() {
    let submitted = queue::submission(".", args("Fan.java --retries 2")).unwrap();
    assert_eq!(submitted.change.retries, Some(2));
    assert_eq!(submitted.change.machine, None);
    let Action::Set { change, .. } = queue::change(args("J7 --retries 0"), false).unwrap() else { panic!() };
    assert_eq!(change.retries, Some(0));
    let Action::Again { change, .. } = queue::change(args("J7 --machine auto --retries 3"), true).unwrap() else {
        panic!()
    };
    assert_eq!(change.machine, Some(Choice::Auto));
    assert_eq!(change.retries, Some(3));
    for bad in ["-1", "1.5", "auto", "4294967296"] {
        assert!(queue::change(args(&format!("J7 --retries {bad}")), false).is_err());
    }
}

#[test]
fn numbered_submissions_use_the_project_config_only_when_requested() {
    let home = env::temp_dir().join(format!("cq-{}-project", std::process::id()));
    fs::create_dir(&home).unwrap();
    let root = home.to_str().unwrap();
    let file = home.join("comsolq.toml");
    fs::write(&file, "[project]\ncode = 'fn'\nname = 'fan-noise'\n").unwrap();
    assert_eq!(
        experiments::command(root, args("register")).unwrap(),
        Some(Action::RegisterProject { code: "FN".into(), name: "fan-noise".into() })
    );
    let plain = queue::submission(root, args("Fan.java --machine win")).unwrap();
    assert_eq!((plain.project, plain.experiment), (None, None));
    let submit =
        queue::submission(root, args("Fan.java --round 8 --task-key base --set-key fine --machines win,mac")).unwrap();
    assert_eq!(submit.project.as_deref(), Some("fan-noise"));
    let spec = submit.experiment.unwrap();
    assert_eq!(spec.code, "FN");
    assert_eq!(spec.round, 8);
    assert_eq!(spec.task_key.as_deref(), Some("base"));
    assert_eq!(spec.parameter_key.as_deref(), Some("fine"));
    assert_eq!(spec.machines, ["win", "mac"]);
    let new = queue::submission(root, args("Fan.java --new-round --runs inputs.csv")).unwrap();
    assert_eq!(new.experiment.unwrap().round, 0);
    let fixed = queue::submission(root, args("Fan.java --experiment FN8.2.3")).unwrap().experiment.unwrap();
    assert_eq!((fixed.task, fixed.parameter_set), (Some(2), Some(3)));
    for invalid in [
        "--experiment SC8.2.3",
        "--experiment FN8.2.3-W",
        "--experiment FN8.2.3 --task 2",
        "--round 0",
        "--round 8 --new-round",
        "--round 8 --project snap-clip",
        "--round 8 --machine win --machines win,mac",
        "--round 8 --machines win,WIN",
        "--round 8 --machines win,auto",
        "--machines win,mac",
        "--set-key fine",
    ] {
        assert!(queue::submission(root, args(&format!("Fan.java {invalid}"))).is_err(), "{invalid}");
    }
    fs::write(&file, "[project]\ncode = ").unwrap();
    assert!(queue::submission(root, args("Fan.java --round 8")).is_err());
    fs::remove_file(file).unwrap();
    fs::remove_dir(home).unwrap();
}

#[test]
fn history_links_and_controls_require_exact_job_ids() {
    assert!(matches!(experiments::command(".", args("link J2.1 --experiment FN8.2.1")).unwrap(),
        Some(Action::LinkExperiment { job, experiment }) if job == "J2.1" && experiment == "FN8.2.1"));
    assert!(experiments::command(".", args("link J2 J3 --experiment FN8.2.1")).is_err());
    assert!(experiments::command(".", args("link J2 --experiment FN8.2.1-W")).is_err());
    assert!(queue::stop(args("FN8.2.1-W")).is_err());
    assert!(files::clean(args("FN8.2.1-W all")).is_err());
    assert!(queue::change(args("FN8.2.1 --cores 1"), false).is_err());
}

#[test]
fn old_engines_cannot_silently_ignore_submission_options() {
    let mut runner = Runner::new(&mut args("--as owner"), &[], true).unwrap();
    runner.home = env::temp_dir().join(format!("cq-{}-old-engine", std::process::id()));
    fs::create_dir(&runner.home).unwrap();
    runner.context.project = runner.home.to_str().unwrap().to_owned();
    let listener = Listener::bind(&runner.home).unwrap();
    let cases = ["Fan.java --experiment FN8.2.1 --machines win,mac", "fan.py", "Fan.java --request-id first"];
    let engine = thread::spawn(move || {
        for _ in cases {
            let mut stream = listener.accept().unwrap();
            assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Request::State);
            stream.send(&Answer::State(Box::default())).unwrap();
        }
    });
    for case in cases {
        let error = queue::submit(&runner, args(case)).unwrap_err();
        assert!(error.text.contains("Nothing was submitted"), "{case}");
    }
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(runner.home.join(file)).unwrap();
    }
    fs::remove_dir(runner.home).unwrap();
}

#[test]
fn python_submissions_preserve_declared_files_and_use_named_environments() {
    let plain = queue::submission(".", args("fan.py")).unwrap();
    assert_eq!(plain.python, Some(Box::default()));
    assert_eq!(plain.request_id, None);
    let submit = queue::submission(
        ".",
        args(
            "fan.py seed_id=002 --python science --input data.csv --requires numpy,scipy --input helpers.py \
             --output *.csv --output final.json --request-id fan-2 --again --each gap=1,2",
        ),
    )
    .unwrap();
    assert_eq!(submit.files.len(), 1);
    assert!(Path::new(&submit.files[0]).is_absolute());
    assert_eq!(submit.params, [("seed_id".to_owned(), "002".to_owned())]);
    assert_eq!(submit.each[0].1, ["1", "2"]);
    assert!(submit.again);
    assert_eq!(json!(submit)["requestId"], "fan-2");
    let python = submit.python.unwrap();
    assert_eq!(python.environment, "science");
    assert_eq!(python.requires, ["numpy", "scipy"]);
    assert_eq!(python.inputs, ["data.csv", "helpers.py"]);
    assert_eq!(python.outputs, ["*.csv", "final.json"]);
    assert!(queue::submission(".", args("Fan.java --request-id first")).unwrap().python.is_none());
    for bad in [
        "Fan.java --python default",
        "Fan.mph --input data.csv",
        "fan.py Fan.java",
        "fan.py --study std1",
        "fan.py --keep-model",
        "fan.py --requires numpy,,scipy",
        "fan.py --python /bin/python",
        "fan.py --input --output *.csv",
        "fan.py --request-id",
        "fan.py --request-id first --request-id second",
    ] {
        assert!(parse_submit(args(bad)).is_err(), "{bad}");
    }
    assert!(queue::measure(args("fan.py")).is_err());
}

#[test]
fn submit_carries_unexpanded_inputs_in_order() {
    let action = parse_submit(args(
        "Ring.java plate.mph h=3 --each gap=1,2 --each width=5,7,9 --priority low --cores auto --gpu on \
         --machine win --keep-model --tell first --again",
    ))
    .unwrap();
    let Action::Submit(submit) = action else { panic!() };
    assert_eq!(submit.files.len(), 2);
    assert!(submit.files.iter().all(|file| Path::new(file).is_absolute()));
    assert!(submit.files[0].ends_with("Ring.java"));
    assert_eq!(submit.params, [("h".into(), "3".into())]);
    assert_eq!(
        submit.each,
        [("gap".into(), vec!["1".into(), "2".into()]), ("width".into(), vec!["5".into(), "7".into(), "9".into()]),]
    );
    assert_eq!(submit.tell, Tell::First);
    assert!(submit.again);
    assert_eq!(submit.change.priority, Some(Priority::Low));
    assert_eq!(submit.change.cores, Some(Choice::Auto));
    assert_eq!(submit.change.gpu, Some(Choice::Fixed(Gpu::On)));
    assert_eq!(submit.change.keep_model, Some(true));
    let Action::Submit(csv) = parse_submit(args("Arm.java --runs missing.csv")).unwrap() else { panic!() };
    assert!(Path::new(&csv.runs.unwrap()).is_absolute());
    assert_eq!(csv.project, None);
}

#[test]
fn submit_distinguishes_project_and_job_names() {
    let words = ["Arm.java", "--project", "test Sonic", "--name", "Arm sweep"];
    let action = parse_submit(Args::new(words.into_iter().map(String::from).collect())).unwrap();
    let Action::Submit(submit) = action else { panic!() };
    assert_eq!(submit.project.as_deref(), Some("test Sonic"));
    assert_eq!(submit.name.as_deref(), Some("Arm sweep"));
    assert!(parse_submit(args("Arm.java --project")).is_err());
    assert!(parse_submit(args("Arm.java --project first --project second")).is_err());
}

#[test]
fn priorities_follow_the_queue_order() {
    let priorities = [Priority::Cutoff, Priority::High, Priority::Medium, Priority::Low];
    assert!(priorities.is_sorted());
    for (name, priority) in ["cutoff", "high", "medium", "low"].into_iter().zip(priorities) {
        let Action::Set { change, .. } = queue::change(args(&format!("J1 --priority {name}")), false).unwrap() else {
            panic!()
        };
        assert_eq!(change.priority, Some(priority));
        assert_eq!(json!(priority), name);
    }
    assert!(queue::change(args("J1 --priority normal"), false).is_err());
}

#[test]
fn measure_takes_one_file_or_a_size() {
    assert_eq!(
        queue::measure(args("--unknowns 500000 --kind eigen")).unwrap(),
        Action::Measure(Measure::Unknowns { unknowns: 500000, kind: ModelKind::Eigen })
    );
    assert!(matches!(queue::measure(args("Arm.mph --study std1 x=1")).unwrap(),
        Action::Measure(Measure::File { file, study: Some(tag), params }) if tag == "std1" && file.ends_with("Arm.mph") && params.len()==1));
    assert!(queue::measure(args("Arm.java Ring.java")).is_err());
    assert!(queue::measure(args("--unknowns 0 --kind load")).is_err());
}

#[test]
fn auto_is_distinct_from_omitting_a_setting_even_over_json() {
    let action = queue::change(args("J1 J2.3 --cores auto --keep-model off --gpu off"), false).unwrap();
    let json = serde_json::to_string(&action).unwrap();
    let Action::Set { jobs, change } = serde_json::from_str(&json).unwrap() else { panic!() };
    assert_eq!(jobs, ["J1", "J2.3"]);
    assert_eq!(change.cores, Some(Choice::Auto));
    assert_eq!(change.memory, None);
    assert_eq!(change.gpu, Some(Choice::Fixed(Gpu::Off)));
    assert_eq!(change.keep_model, Some(false));
    assert!(matches!(queue::move_jobs(args("J2 --after J1 --machine win")).unwrap(),
        Action::Move { place: Place::After(id), machine: Some(Choice::Fixed(name)), .. } if id == "J1" && name == "win"));
    assert!(matches!(queue::stop(args("J2.1 J3 --kill --note gap")).unwrap(),
        Action::Stop { jobs, mine:false, waiting_only:false, keep:false, note: Some(note) } if jobs == ["J2.1", "J3"] && note == "gap"));
    assert!(matches!(queue::stop(args("J2.1 --waiting-only")).unwrap(),
        Action::Stop { jobs, waiting_only:true, keep:true, .. } if jobs == ["J2.1"]));
}

#[test]
fn guarded_set_carries_the_reviewed_runs_and_never_falls_back_to_plain_set() {
    let run = |id| {
        json!({
            "id":id, "state":"waiting", "attempts":0, "priority":"medium", "keepModel":false, "canUseGpu":true,
            "set":{"cores":4, "machine":null, "memory":null, "gpu":null}
        })
    };
    let mut seen = json!([run("J2.1"), run("J2.3")]);
    seen[0]["retries"] = json!(0);
    let command = |jobs: &str, guard: &Value| args(&format!("{jobs} --cores 2 --expect {guard}"));
    let action = queue::change(command("J2.1 J2.3", &seen), false).unwrap();
    let wire = json!(action);
    assert_eq!(wire["guardedSet"]["expected"], seen);
    assert!(wire.get("set").is_none());
    let Action::GuardedSet { change, .. } = serde_json::from_value(wire).unwrap() else { panic!() };
    assert_eq!(change.cores, Some(Choice::Fixed(2)));
    for jobs in ["J2.1", "J2", "J2.3 J2.1", "J2.1 J2.3 J3"] {
        assert!(queue::change(command(jobs, &seen), false).is_err());
    }
    assert!(queue::change(command("J2.1 J2.3", &seen), true).is_err());
    assert!(queue::change(args("J2.1 --cores 2 --expect invalid"), false).is_err());
    let mut incomplete = run("J2.1");
    incomplete["set"].as_object_mut().unwrap().remove("cores");
    assert!(queue::change(command("J2.1", &json!([incomplete])), false).is_err());
}

#[test]
fn bad_options_never_reach_the_engine() {
    assert!(queue::change(args("J1 --cores 0"), false).is_err());
    assert!(queue::move_jobs(args("J1 --first --before J2")).is_err());
    assert!(queue::stop(args("J1 --mine")).is_err());
    assert!(queue::stop(args("--kill")).is_err());
    assert!(queue::stop(args("J1 --note --kill bad")).is_err());
    assert!(parse_submit(args("Arm.java --each gap=1,,2")).is_err());
    assert!(parse_submit(args("Arm.java --tell each --tell first")).is_err());
    assert!(args("--for 18446744073709551615d").seconds("--for").is_err());
    assert!(args("--for 1日").seconds("--for").is_err());
    assert!(args("--mine --project other").project().is_err());
    assert_eq!(args("--for 25m").seconds("--for").unwrap(), Some(1500));
}

#[test]
fn file_actions_require_unambiguous_targets() {
    assert!(matches!(files::fetch(args("J2 J3.4 --to results/subdir --replace")).unwrap(),
        Action::Fetch { jobs, kinds, to, replace:true } if jobs == ["J2","J3.4"] && kinds == [Kind::Results] && Path::new(&to).is_absolute()));
    assert!(matches!(files::clean(args("--older 30d all --unfetched")).unwrap(),
        Action::Clean { jobs, kinds, files: None, older_seconds: Some(2592000), unfetched: true, preview: None } if jobs.is_empty() && kinds == Kind::ALL));
    assert!(matches!(files::clean(args("J1 model --preview token")).unwrap(),
        Action::Clean { jobs, preview: Some(token), .. } if jobs == ["J1"] && token == "token"));
    assert!(files::clean(args("J1 model --preview")).is_err());
    assert!(matches!(files::clean(args("--file J2/results/J2.1/a.csv --file J2/logs/J2.2/b.log")).unwrap(),
        Action::Clean { files: Some(paths), jobs, kinds, .. } if paths.len() == 2 && jobs.is_empty() && kinds.is_empty()));
    for bad in [
        "--file",
        "--file J2/results/",
        "--file J2/results/../a",
        "J2 all --file J2/results/a",
        "--older 1d --file J2/results/a",
    ] {
        assert!(files::clean(args(bad)).is_err(), "{bad}");
    }
    for line in ["", "J1", "all", "J1 --older 1d all", "J2.0 model", "J2 models", "--older 0s model"] {
        assert!(files::clean(args(line)).is_err(), "{line}");
    }
    assert!(files::fetch(args("J2")).is_err());
}

#[test]
fn timeline_exports_all_pages_and_import_sends_the_checked_file() {
    use comsolq_shared::queue::{Request as Queue, Timeline};
    let home = env::temp_dir().join(format!("cq-{}-timeline", std::process::id()));
    fs::create_dir(&home).unwrap();
    let mut runner = Runner::new(&mut args("--as owner"), &[], true).unwrap();
    runner.home.clone_from(&home);
    let listener = Listener::bind(&home).unwrap();
    let runs: Vec<_> = (1..=61)
        .rev()
        .map(|n| {
            json!({
                "source":"", "id":format!("J{n}"), "name":"Blade", "project":"fan-noise",
                "machine":"win", "machineName":"Windows", "cores":4, "startMs":0, "endMs":n,
                "state":"done", "replay":false
            })
        })
        .collect();
    let expected = json!({"total":61,"runs":runs});
    let data = expected.clone();
    let engine = thread::spawn(move || {
        let page = |offset| {
            let mut stream = listener.accept().unwrap();
            let call = stream.receive::<Call>().unwrap().unwrap();
            assert_eq!(call.request, Queue::Timeline { offset }.into());
            let part = if offset == 0 { &runs[..60] } else { &runs[60..] };
            let report = Report { code: 0, message: String::new(), undo: None, data: json!({"total":61,"runs":part}) };
            stream.send(&Answer::Report(Box::new(report))).unwrap();
        };
        for offset in [0, 60, 0, 60] {
            page(offset);
        }
        for _ in 0..4 {
            let mut stream = listener.accept().unwrap();
            assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Request::State);
            let mut timeline: Timeline = serde_json::from_value(data.clone()).unwrap();
            timeline.runs.truncate(60);
            let state = comsolq_shared::State { now: 1., paused: true, timeline, ..Default::default() };
            stream.send(&Answer::State(Box::new(state))).unwrap();
            page(60);
        }
        let mut stream = listener.accept().unwrap();
        let call = stream.receive::<Call>().unwrap().unwrap();
        assert_eq!(call.who, "owner");
        let timeline: Timeline = serde_json::from_value(data).unwrap();
        assert_eq!(call.request, Queue::ImportTimeline { source: "Other".into(), timeline }.into());
        stream.send(&Answer::done("Imported.", None)).unwrap();
    });
    let export = queue::timeline(&runner, args("")).unwrap().text;
    assert_eq!(serde_json::from_str::<Value>(&export).unwrap(), expected);
    runner.json = false;
    let text = queue::timeline(&runner, args("")).unwrap().text;
    assert!(text.contains("J61 · Blade") && text.contains("J1 · Blade") && text.contains("COMSOL"));
    assert!(queue::timeline(&runner, args("--slots")).is_err());
    runner.json = true;
    for bad in [
        "--slots --earlier --later",
        "--slots --focus NaN",
        "--slots --focus 1.1",
        "--slots --span -1",
        "--slots --zoom 2 --at NaN",
        "--slots --zoom -2 --at -0.1",
        "--slots --at 0.5",
        "--slots --zoom 1.5",
    ] {
        assert!(queue::timeline(&runner, args(bad)).is_err());
    }
    let slots = |line| serde_json::from_str::<Value>(&queue::timeline(&runner, args(line)).unwrap().text).unwrap();
    let view = slots("--slots");
    assert_eq!(view["paused"], true);
    assert_eq!(view["rows"], json!([]));
    assert_eq!(view["timeline"]["tracks"][0]["runs"].as_array().unwrap().len(), 61);
    assert!(view["counts"].as_array().unwrap().iter().any(|c| c["word"] == "done" && c["jobs"] == 61));
    let schedule = &view["schedule"];
    // All spans the idle time after the last run, up to the live edge.
    assert_eq!(schedule["showNow"], true);
    assert_eq!(schedule["live"], true);
    assert_eq!(schedule["now"], 1.0);
    let clips = schedule["lanes"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 61);
    assert!(clips.iter().all(|c| c["rows"] == 1 && c["cores"] == "4 cores"));
    let zoom = slots("--slots --span 1 --focus 0.5 --earlier");
    assert!(zoom["spans"].as_array().unwrap().iter().any(|s| s["minutes"] == 1));
    assert!(zoom["schedule"]["range"].is_string());
    let inward = slots("--slots --zoom 1 --at 0.5");
    assert_ne!(inward["schedule"]["range"], schedule["range"]);
    assert_eq!(inward["schedule"]["showNow"], false);
    assert_eq!(inward["schedule"]["live"], false);
    assert_eq!(inward["schedule"]["later"], true);
    assert_eq!(inward["schedule"]["canZoomOut"], true);
    let outward = slots("--slots --focus 0.5 --zoom -3");
    assert_eq!(outward["schedule"], *schedule);
    runner.json = false;
    let file = home.join("runs.json");
    let import = || Args::new(vec!["import".into(), file.to_str().unwrap().into(), "--source".into(), "Other".into()]);
    fs::write(&file, r#"{"total":0,"runs":[],"unexpected":true}"#).unwrap();
    assert!(queue::timeline(&runner, import()).is_err());
    fs::write(&file, export).unwrap();
    runner.context.dry_run = true;
    assert!(queue::timeline(&runner, import()).unwrap_err().text.contains("no preview"));
    runner.context.dry_run = false;
    assert_eq!(queue::timeline(&runner, import()).unwrap().text, "Imported.");
    engine.join().unwrap();
    for file in ["runs.json", "engine.sock", "engine.lock"] {
        fs::remove_file(home.join(file)).unwrap();
    }
    fs::remove_dir(home).unwrap();
}

#[test]
fn help_is_available_without_the_engine() {
    for (command, option) in [
        ("stop", "--waiting-only"),
        ("clean", "--preview TOKEN"),
        ("clean", "--file PATH"),
        ("recording", "--interval 2|5|10"),
        ("progress", "--all-projects"),
        ("progress", "--batch JOB"),
        ("progress", "--eta"),
        ("watch", "watch [--project NAME]"),
    ] {
        assert!(HELP.contains(option));
        assert!(help(args(command), false).unwrap().text.contains(option));
    }
    for command in [
        "submit",
        "project",
        "measure",
        "show",
        "set",
        "move",
        "pause",
        "resume",
        "stop",
        "again",
        "wait",
        "inbox",
        "list",
        "files",
        "fetch",
        "clean",
        "machine",
        "python",
        "recording",
        "engine",
        "agent",
        "undo",
        "timeline",
    ] {
        let answer: Value = serde_json::from_str(&help(args(command), true).unwrap().text).unwrap();
        assert!(!answer["help"].as_str().unwrap().is_empty());
    }
}

fn watch(name: &str, replies: Vec<(u8, &'static str, Value)>, timeout: bool, follow: bool) -> Output {
    let mut runner = Runner::new(&mut args("--as Codex --dry-run --any"), &[], true).unwrap();
    let home = env::temp_dir().join(format!("cq-{}-{name}", std::process::id()));
    fs::create_dir(&home).unwrap();
    runner.home = home.clone();
    let listener = Listener::bind(&home).unwrap();
    let jobs = vec!["J1".to_owned()];
    let action = if follow { Action::Show { jobs, lines: None, follow } } else { Action::Wait { jobs, wake: false } };
    let expected = action.clone();
    let (finished, stop) = std::sync::mpsc::channel();
    let engine = thread::spawn(move || {
        let mut stream = listener.accept().unwrap();
        assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Request::Notify);
        for (code, message, data) in replies {
            stream.send(&Answer::Notice).unwrap();
            let mut connection = listener.accept().unwrap();
            let call = connection.receive::<Call>().unwrap().unwrap();
            assert_eq!(call.who, "Codex");
            let Request::Work(request) = call.request else { panic!() };
            assert_eq!(request.action, expected);
            assert!(request.context.dry_run && request.context.any);
            assert!(Path::new(&request.context.project).is_absolute());
            let report = Report { message: message.into(), data, code, undo: None };
            connection.send(&Answer::Report(Box::new(report))).unwrap();
        }
        if timeout {
            stop.recv_timeout(Duration::from_secs(3)).unwrap();
        }
    });
    let limit = timeout.then_some(Duration::from_millis(150));
    let answer = runner.watch(action, limit).unwrap();
    if timeout {
        finished.send(()).unwrap();
    }
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(home.join(file)).unwrap();
    }
    fs::remove_dir(home).unwrap();
    answer
}

#[test]
fn undo_sends_the_project_and_only_explicit_overrides_even_when_called_as_owner() {
    let home = env::temp_dir().join(format!("cq-{}-undo", std::process::id()));
    fs::create_dir(&home).unwrap();
    let listener = Listener::bind(&home).unwrap();
    let engine = thread::spawn(move || {
        for any in [false, true] {
            let mut stream = listener.accept().unwrap();
            let call = stream.receive::<Call>().unwrap().unwrap();
            let Request::Undo { number, context } = call.request else { panic!() };
            assert_eq!(number, 812);
            assert_eq!(context.any, any);
            assert!(context.dry_run);
            let project = Path::new(&context.project);
            assert!(project.is_absolute());
            assert_eq!(project.canonicalize().unwrap(), project);
            stream.send(&Answer::done("Preview.", None)).unwrap();
        }
    });
    for flags in ["--as owner --dry-run", "--as owner --dry-run --any"] {
        let mut runner = Runner::new(&mut args(flags), &[], false).unwrap();
        runner.home.clone_from(&home);
        assert_eq!(runner.undo(args("812")).unwrap(), "Preview.");
    }
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(home.join(file)).unwrap();
    }
    fs::remove_dir(home).unwrap();
}

#[test]
fn waiting_is_silent_until_progress_even_when_the_code_is_the_same() {
    let answer =
        watch("news", vec![(4, "waiting", json!({"pending":true})), (4, "first", json!({"id":"J1"}))], false, false);
    assert_eq!(answer.code, 4);
    let json: Value = serde_json::from_str(&answer.text).unwrap();
    assert_eq!(json["message"], "first");
    assert_eq!(json["data"]["id"], "J1");
}

#[test]
fn deadline_returns_the_latest_report_without_another_pulse() {
    let answer = watch("limit", vec![(4, "still running", json!({"pending":true}))], true, false);
    assert_eq!(answer.code, 4);
    assert!(answer.text.contains("still running"));
}

#[test]
fn follow_exits_at_the_last_stage() {
    let answer = watch("follow", vec![(4, "10%", json!({})), (0, "done", json!({}))], false, true);
    assert_eq!(answer.code, 0);
    assert!(answer.text.contains("done"));
}

#[test]
fn forwarded_state_refuses_helper_controls_even_in_a_preview() {
    let mut runner = Runner::new(&mut args("--as owner"), &[], true).unwrap();
    runner.context.session = None;
    runner.home = env::temp_dir().join(format!("cq-{}-forward", std::process::id()));
    fs::create_dir(&runner.home).unwrap();
    let listener = Listener::bind(&runner.home).unwrap();
    let engine = thread::spawn(move || {
        for _ in 0..2 {
            let mut stream = listener.accept().unwrap();
            assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Request::State);
            let state = comsolq_shared::State { via_helper: true, ..Default::default() };
            stream.send(&Answer::State(Box::new(state))).unwrap();
        }
    });
    for (dry_run, line) in [(true, "Lab --reconnect"), (false, "Lab --stop-helper")] {
        runner.context.dry_run = dry_run;
        let failure = settings::machine(&runner, args(line)).unwrap_err();
        assert_eq!(failure.code, 2);
        assert!(failure.text.contains("owner on the queue computer"));
    }
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(runner.home.join(file)).unwrap();
    }
    fs::remove_dir(runner.home).unwrap();
}

#[test]
fn previews_never_touch_login_or_the_engine() {
    let mut runner = Runner::new(&mut args("--dry-run"), &[], true).unwrap();
    runner.home = env::temp_dir().join(format!("cq-{}-preview", std::process::id()));
    fs::create_dir(&runner.home).unwrap();
    for order in ["start", "stop", "restart", "install --window test-app", "uninstall"] {
        let preview = settings::engine(&runner, args(order)).unwrap();
        let data: Value = serde_json::from_str(&preview.text).unwrap();
        assert_eq!(data["dryRun"], true);
        assert_eq!(data["installed"], false);
        assert!(data["message"].as_str().unwrap().starts_with("Preview only."));
    }
    runner.context.dry_run = false;
    for order in ["install", "uninstall", "start --window test-app", "log --lines 0", "log --lines 1001"] {
        assert_eq!(settings::engine(&runner, args(order)).unwrap_err().code, 2);
    }
    assert_eq!(fs::read_dir(&runner.home).unwrap().count(), 0);
    fs::remove_dir(runner.home).unwrap();
}

#[test]
fn offline_status_and_log_survive_rotation() {
    let mut runner = Runner::new(&mut args(""), &[], true).unwrap();
    runner.home = env::temp_dir().join(format!("cq-{}-offline", std::process::id()));
    fs::create_dir(&runner.home).unwrap();
    let old = runner.home.join("engine.log.1");
    let latest = runner.home.join("engine.log");
    fs::write(&old, "2026-01-01 10:00:00 Started, version 1.2.3.\n2026-01-01 10:00:05 Idle.\n").unwrap();
    fs::write(&latest, "2026-01-01 10:00:10 Stopped. Requested by owner.\n").unwrap();
    for order in ["status", ""] {
        let status = settings::engine(&runner, args(order)).unwrap();
        let data: Value = serde_json::from_str(&status.text).unwrap();
        assert_eq!(status.code, 5);
        assert_eq!(data["version"], "1.2.3");
        assert_eq!(data["running"], false);
        assert!(data["lastStop"].as_str().unwrap().contains("owner"));
    }
    let answer = settings::engine(&runner, args("log --lines 2")).unwrap();
    let data: Value = serde_json::from_str(&answer.text).unwrap();
    assert_eq!(data["lines"], json!(["2026-01-01 10:00:05 Idle.", "2026-01-01 10:00:10 Stopped. Requested by owner."]));
    fs::remove_file(old).unwrap();
    fs::remove_file(latest).unwrap();
    fs::remove_dir(runner.home).unwrap();
}
