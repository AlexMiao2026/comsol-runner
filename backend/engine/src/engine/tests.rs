use super::*;
use crate::shared::example;
use comsolq_shared::files::Request::Inside;
use comsolq_shared::queue::Request::Pause;
use comsolq_shared::queue::RunCounts;
use comsolq_shared::settings::{Change, Request::Change as Set};
use comsolq_shared::work::{Context, Measure, ModelKind};
use std::sync::mpsc::{Receiver, TryRecvError, channel, sync_channel};
use std::time::Duration;

#[test]
fn worker_bursts_keep_repeated_samples_and_commands_in_order() {
    use comsolq_engine::runs::worker::{Event, Sample};
    let (tx, rx) = channel();
    let pool = Pool::new(tx.clone());
    let post = pool.receiver();
    let send = |id, memory_mb| {
        let sample = Sample { memory_mb, ..Sample::default() };
        let update = execution::Update::Event(Event::Usage(sample));
        assert!(post(execution::Notice::local(id, update)));
    };
    for n in 1..=114 {
        send(1, n);
    }
    for id in 2..=12 {
        send(id, 1);
    }
    let (states, _news) = sync_channel(1);
    tx.send(Order::Watch { states }).unwrap();
    let mut seen = vec![];
    let mut buffered = rx.try_recv().ok();
    while let Some(id) = next_run(&mut buffered, &seen) {
        seen.push(id);
        let batch = pool.take_run(id);
        assert_eq!(batch[0].attempt, id);
        assert_eq!(batch.len(), if id == 1 { 16 } else { 1 });
        pool.finish_run(id, None);
        buffered = rx.try_recv().ok();
    }
    assert_eq!(seen, (1..=12).collect::<Vec<_>>());
    assert!(matches!(buffered, Some(Order::Watch { .. })));
    buffered = rx.try_recv().ok();
    assert!(next_run(&mut buffered, &seen).is_none());
    let mut n = 17;
    while n <= 114 {
        assert_eq!(next_run(&mut buffered, &[]), Some(1));
        for notice in pool.take_run(1) {
            let execution::Update::Event(Event::Usage(sample)) = notice.update else { panic!() };
            assert_eq!(sample.memory_mb, n);
            n += 1;
        }
        pool.finish_run(1, None);
        buffered = rx.try_recv().ok();
    }
    assert!(buffered.is_none());
}

#[test]
fn a_failed_batch_stays_ahead_of_new_readings_without_blocking_other_attempts() {
    use comsolq_engine::runs::worker::{Event, Sample};
    let (tx, rx) = channel();
    let pool = Pool::new(tx);
    let post = pool.receiver();
    let send = |id, memory_mb| {
        let sample = Sample { memory_mb, ..Sample::default() };
        let update = execution::Update::Event(Event::Usage(sample));
        assert!(post(execution::Notice::local(id, update)));
    };
    send(1, 100);
    assert_eq!(next_run(&mut rx.try_recv().ok(), &[]), Some(1));
    let batch = pool.take_run(1);
    send(1, 200);
    send(2, 300);
    pool.finish_run(1, Some(batch));
    assert_eq!(next_run(&mut rx.try_recv().ok(), &[]), Some(2));
    assert_eq!(pool.take_run(2).len(), 1);
    pool.finish_run(2, None);
    assert!(rx.try_recv().is_err());
    let retry = pool.take_run(1);
    let memory: Vec<_> = retry
        .into_iter()
        .map(|notice| match notice.update {
            execution::Update::Event(Event::Usage(sample)) => sample.memory_mb,
            _ => panic!(),
        })
        .collect();
    assert_eq!(memory, [100, 200]);
    pool.finish_run(1, None);
}

fn ask(engine: &mut Engine, request: impl Into<Request>) -> Answer {
    let answer = engine.answer(Call { who: "owner".into(), command: None, request: request.into() }).unwrap();
    engine.tell_changes().unwrap();
    answer
}

fn state(answer: Answer) -> Box<State> {
    let Answer::State(state) = answer else { panic!("no state") };
    state
}

fn observer(news: &Receiver<Answer>) -> impl FnMut() -> Box<State> {
    let mut current = Box::<State>::default();
    move || {
        match news.try_recv().unwrap() {
            Answer::State(snapshot) => current = snapshot,
            Answer::Pulse(update) => update.apply(&mut current),
            _ => panic!("unexpected watch message"),
        }
        current.clone()
    }
}

#[test]
fn python_capacity_requires_a_current_report_from_an_online_helper() -> Result<()> {
    use comsolq_shared::python::PythonEnvironment;
    use std::sync::Arc;

    let mut engine = Engine::load(example::database(), Computer::read()?)?;
    let state = &mut engine.state;
    assert_eq!(state.python_version, 1);
    state.machines[0].address = Some("lab".into());
    let environments = Arc::new(vec![PythonEnvironment { name: "science".into(), ..Default::default() }]);
    let report = |_: &str| Some(environments.clone());
    engine.python.refresh(state, report);
    assert_eq!(state.python_environments["win"], *environments);
    state.machines[0].online = false;
    engine.python.refresh(state, |_| panic!("Do not query an expired helper."));
    assert!(state.python_environments.is_empty());
    state.machines[0].online = true;
    engine.python.refresh(state, report);
    assert_eq!(state.python_environments["win"], *environments);
    engine.python.refresh(state, |_| None);
    assert!(state.python_environments.is_empty());
    engine.python.refresh(state, report);
    state.machines.clear();
    engine.python.refresh(state, report);
    assert!(state.python_environments.is_empty());
    Ok(())
}

#[test]
fn resource_updates_reach_windows_without_requerying_waiters() -> Result<()> {
    let mut engine = Engine::load(example::database(), Computer::read()?)?;
    let home = tempfile::tempdir()?;
    let log = Log::of(home.path());
    let pool = Pool::new(channel().0);
    let (states, window) = sync_channel(1);
    engine.watch(states)?;
    let _ = window.try_recv()?;
    engine.tell()?;
    let _ = window.try_recv()?;
    let mut clients = Vec::new();
    for _ in 0..4 {
        let (states, inbox) = sync_channel(1);
        engine.handle(Order::Notify { states }, &pool, &log, |_| None)?;
        assert!(matches!(inbox.try_recv()?, Answer::Notice));
        clients.push(inbox);
    }
    for _ in 0..12 {
        engine.changed.usage = true;
        engine.tell()?;
        assert!(matches!(window.try_recv()?, Answer::Pulse(_)));
        assert!(clients.iter().all(|c| matches!(c.try_recv(), Err(TryRecvError::Empty))));
    }
    ask(&mut engine, Pause { paused: true });
    assert!(clients.iter().all(|c| matches!(c.try_recv(), Ok(Answer::Notice))));
    engine.pulse()?;
    assert!(clients.iter().all(|c| matches!(c.try_recv(), Ok(Answer::Notice))));
    Ok(())
}

#[test]
fn a_slow_reader_resumes_with_a_snapshot() {
    let mut engine = Engine::load(example::database(), Computer::read().unwrap()).unwrap();
    let (states, news) = sync_channel(1);
    engine.watch(states).unwrap();
    ask(&mut engine, Pause { paused: true });
    assert!(!state(news.try_recv().unwrap()).paused);
    engine.pulse().unwrap();
    assert_eq!(*state(news.try_recv().unwrap()), engine.state);
    engine.pulse().unwrap();
    assert!(matches!(news.try_recv().unwrap(), Answer::Pulse(_)));
}

#[test]
fn reads_pulses_and_changes_leave_jobs_and_folders_alone() {
    let mut engine = Engine::load(example::database(), Computer::read().unwrap()).unwrap();
    // Both full reads must fail now. A request for the files inside one folder still works.
    engine.db.execute_batch("CREATE TEMP VIEW submission AS SELECT * FROM unexpected_read").unwrap();
    assert!(queue::read(&engine.db).is_err());
    assert!(files::read(&engine.db).is_err());

    engine.pulse().unwrap();
    let (states, news) = sync_channel(1);
    engine.watch(states).unwrap();
    let mut next = observer(&news);
    let first = next();
    assert_eq!((first.jobs.len(), first.folders.len()), (4, 2));
    let (second, other) = sync_channel(1);
    engine.watch(second).unwrap();
    assert_eq!(state(other.try_recv().unwrap()).jobs, first.jobs);
    drop(other);

    engine.state.now = 0.0;
    assert!(state(ask(&mut engine, Request::State)).now > 0.0);
    assert!(
        matches!(ask(&mut engine, Inside { folder: "J2".into() }), Answer::Inside { files, .. } if files.len() == 3)
    );
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));

    engine.state.machines[0].others.memory = 0.0;
    engine.pulse().unwrap();
    let Answer::Pulse(pulse) = news.try_recv().unwrap() else { panic!("expected resource readings") };
    assert!(pulse.machines[0].others.memory > 0.0);
    assert_eq!(engine.watchers.len(), 1);
    let pause = Pause { paused: true };
    let Answer::Done { undo: Some(number), .. } = ask(&mut engine, pause.clone()) else { panic!("not paused") };
    assert!(next().paused);
    assert!(matches!(ask(&mut engine, pause), Answer::Done { undo: None, .. }));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
    ask(&mut engine, Request::Undo { number, context: project() });
    assert!(!next().paused);
    assert!(matches!(ask(&mut engine, Request::Undo { number, context: Context::owner() }), Answer::Refused { .. }));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));

    let limit = Set { machine: "win".into(), change: Change { core_limit: Some(1), ..Change::default() } };
    let Answer::Done { undo: Some(number), .. } = ask(&mut engine, limit) else { panic!("limit not changed") };
    assert_eq!(next().machines[0].core_limit, 1);
    ask(&mut engine, Request::Undo { number, context: project() });
    let restored = next();
    assert_eq!(restored.machines[0].core_limit, first.machines[0].core_limit);
    assert_eq!(restored.jobs, first.jobs);
    assert_eq!(restored.folders, first.folders);
}

#[test]
fn a_command_after_a_failed_refresh_retries_the_pending_read() {
    let mut engine = Engine::load(example::database(), Computer::read().unwrap()).unwrap();
    ask(&mut engine, Pause { paused: true });
    engine.db.execute_batch("CREATE TEMP VIEW setting AS SELECT * FROM unavailable").unwrap();
    let call = Call { who: "owner".into(), command: None, request: Request::State };
    assert!(engine.answer(call).is_err());
    engine.db.execute_batch("DROP VIEW temp.setting").unwrap();
    assert!(state(ask(&mut engine, Request::State)).paused);
}

fn project() -> Context {
    Context { project: "snap-clip".into(), any: false, dry_run: false, session: None }
}

fn work(action: Action) -> work::Request {
    work::Request { action, context: project() }
}

#[test]
fn only_job_changes_and_their_undo_reach_the_watchers() {
    let db = example::database();
    db.execute_batch("INSERT INTO submission_source VALUES (2, 'snap-clip')").unwrap();
    let mut engine = Engine::load(db, Computer::read().unwrap()).unwrap();
    // A change to priority or pause must not read the list of files again.
    engine.db.execute_batch("CREATE TEMP VIEW file AS SELECT * FROM unexpected_read").unwrap();
    let (states, news) = sync_channel(1);
    engine.watch(states).unwrap();
    let mut snapshot = observer(&news);
    let mut next = || snapshot().jobs.pop().unwrap();
    assert!(!next().paused);
    let mut request = work(Action::Pause { jobs: vec!["J2.3".into()], paused: true });
    request.context.dry_run = true;
    assert!(matches!(ask(&mut engine, request.clone()), Answer::Report(_)));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
    request.context.dry_run = false;
    let Answer::Report(report) = ask(&mut engine, request.clone()) else { panic!("not paused") };
    assert!(next().paused);
    assert!(matches!(ask(&mut engine, request), Answer::Report(_)));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
    let number = report.undo.unwrap();
    let mut context = Context { project: "other/snap-clip".into(), ..project() };
    for dry_run in [false, true] {
        context.dry_run = dry_run;
        let refused = ask(&mut engine, Request::Undo { number, context: context.clone() });
        assert!(matches!(refused, Answer::Refused { message } if message.contains("--any")));
    }
    context.any = true;
    let preview = ask(&mut engine, Request::Undo { number, context });
    assert!(matches!(preview, Answer::Done { message, .. } if message.contains("Preview")));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
    assert!(state(ask(&mut engine, Request::State)).jobs.last().unwrap().paused);
    assert!(serde_json::from_str::<Request>(r#"{"undo":{"number":1}}"#).is_err());
    ask(&mut engine, Request::Undo { number, context: Context::owner() });
    assert!(!next().paused);
}

#[test]
fn starting_a_numbered_job_publishes_the_same_suffix_in_files_and_queue() -> Result<()> {
    let db = example::database();
    let spec = comsolq_shared::experiment::ExperimentSpec {
        name: "snap-clip".into(),
        ..comsolq_shared::experiment::ExperimentSpec::parse("SC8.2.1")?
    };
    let experiment = crate::experiments::resolve(&db, &spec, "inputs")?;
    db.execute("UPDATE job SET experiment_id=? WHERE id='J2.3'", [experiment])?;
    let mut engine = Engine::load(db, Computer::read()?)?;
    assert_eq!(engine.state.folders[0].experiments["J2.3"].display_id, "SC8.2.1");
    engine.db.execute_batch(
        "UPDATE job SET state='running' WHERE id='J2.3';
         INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at)
         VALUES('J2.3',1,'win','free',1,1024,'test',0,60000);",
    )?;
    engine.changed.attempt_changed();
    engine.refresh()?;
    let job = engine.state.jobs.iter().find(|job| job.id == "J2.3").unwrap();
    let file = &engine.state.folders[0].experiments["J2.3"];
    assert_eq!(file.display_id, "SC8.2.1-W");
    assert_eq!(Some(file), job.experiment.as_ref());
    engine.db.execute_batch(
        "UPDATE attempt SET ended_at=61000,requeued_why='out of memory' WHERE job_id='J2.3';
         UPDATE job SET state='waiting' WHERE id='J2.3';",
    )?;
    engine.changed.attempt_changed();
    engine.refresh()?;
    assert_eq!(engine.state.folders[0].experiments["J2.3"].display_id, "SC8.2.1");
    Ok(())
}

#[test]
fn stopping_the_last_job_closes_a_folder_and_undo_reopens_it() {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO submission_source VALUES (2, 'snap-clip');
         UPDATE attempt SET ended_at = 99000 WHERE job_id = 'J2.2';
         UPDATE job SET state = 'done', ended_at = 99000 WHERE id = 'J2.2';",
    )
    .unwrap();
    let mut engine = Engine::load(db, Computer::read().unwrap()).unwrap();
    let (states, news) = sync_channel(1);
    engine.watch(states).unwrap();
    let open = || state(news.try_recv().unwrap()).folders[0].open;
    assert!(open());
    let stop =
        work(Action::Stop { jobs: vec!["J2.3".into()], mine: false, waiting_only: false, keep: false, note: None });
    let Answer::Report(report) = ask(&mut engine, stop) else { panic!("not stopped") };
    assert!(!open());
    assert_eq!(engine.state.timeline.total, 4);
    assert_eq!(engine.state.run_counts.unwrap().stopped, 1);
    assert_eq!(engine.state.project_counts["snap-clip"].stopped, 1);
    assert_eq!(engine.state.timeline.runs[0].id, "J2.3");
    assert_eq!(engine.state.timeline.runs[0].start_ms, None);
    ask(&mut engine, Request::Undo { number: report.undo.unwrap(), context: project() });
    assert!(open());
    assert_eq!(engine.state.timeline.total, 3);
    assert_eq!(engine.state.run_counts.unwrap().stopped, 0);
    assert_eq!(engine.state.project_counts["snap-clip"].stopped, 0);
}

#[test]
fn timeline_import_publishes_only_history_and_pulses_use_the_cache() -> Result<()> {
    let mut engine = Engine::load(example::database(), Computer::read()?)?;
    let (states, news) = sync_channel(1);
    engine.watch(states)?;
    let before = state(news.try_recv()?);
    assert_eq!(before.run_counts, Some(RunCounts { done: 2, failed: 0, stopped: 0 }));
    let mut timeline = before.timeline.clone();
    timeline.runs[0].state = comsolq_shared::queue::JobState::Failed;
    timeline.runs[0].project = "motor-mount".into();
    let request = Queue::ImportTimeline { source: "Other".into(), timeline };
    assert!(matches!(ask(&mut engine, request.clone()), Answer::Done { undo: None, .. }));
    let after = state(news.try_recv()?);
    assert_eq!(after.timeline.total, 4);
    assert_eq!(after.run_counts, Some(RunCounts { done: 3, failed: 1, stopped: 0 }));
    assert_eq!(after.project_counts["motor-mount"], RunCounts { done: 0, failed: 1, stopped: 0 });
    assert_eq!(after.project_counts["fan-noise"].done, 2);
    assert_eq!(after.project_counts["snap-clip"].done, 1);
    assert_eq!(after.jobs, before.jobs);
    assert_eq!(after.folders, before.folders);
    assert_eq!(after.machines, before.machines);
    assert!(matches!(ask(&mut engine, request), Answer::Done { undo: None, .. }));
    assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
    let Answer::Report(report) = ask(&mut engine, Queue::Timeline { offset: 1 }) else { panic!() };
    assert_eq!(report.code, 0);
    assert_eq!(report.data["total"], 4);
    assert_eq!(report.data["runs"], serde_json::json!(&after.timeline.runs[1..]));
    engine.db.execute_batch("CREATE TEMP VIEW timeline AS SELECT * FROM unexpected_read")?;
    assert!(queue::timeline::page(&engine.db, 0).is_err());
    engine.pulse()?;
    let mut pulse = after.clone();
    let Answer::Pulse(update) = news.try_recv()? else { panic!("expected a pulse") };
    update.apply(&mut pulse);
    assert_eq!(pulse.timeline, after.timeline);
    assert_eq!(pulse.run_counts, after.run_counts);
    assert_eq!(pulse.project_counts, after.project_counts);
    Ok(())
}

#[test]
fn plan_uses_the_matching_peaks_and_never_starts_unchecked_jobs() {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO job_input(job_id, class, java_io, patterns, min_memory_mb)
           VALUES ('J2.3', 'Clip.class', 0, '[]', 5121);
         UPDATE attempt SET peak_memory_mb = 8192, peak_reserved_mb = 9216, frozen_s = 5 WHERE id = 2;
         UPDATE job SET asked_gpu = 0 WHERE id = 'J2.3';",
    )
    .unwrap();
    let mut engine = Engine::load(db, Computer::read().unwrap()).unwrap();
    let demand = &engine.inputs.jobs["J2.3"];
    assert_eq!(demand.minimum, 6);
    assert_eq!(demand.estimate("win", false).gb, 11);
    assert_eq!(demand.estimate("win", false).seconds, Some(50.));
    assert_eq!(demand.gpu.seconds, None);
    assert_eq!(engine.inputs.jobs.len(), 1);
    let machine = &mut engine.state.machines[0];
    // The fixture owns both budgets, independent of current load on the test host.
    machine.commit = None;
    engine
        .inputs
        .machines
        .insert(machine.id.clone(), comsolq_engine::schedule::Limits { commit_gb: Some(48.), ..Default::default() });
    machine.others = Default::default();
    machine.disk = 100.;
    let starts = planning::plan(&mut engine.state, &engine.inputs).starts;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].id, "J2.3");
    assert_eq!(starts[0].memory, 11);
    assert!(engine.state.jobs[3].is_waiting());
    assert_eq!(engine.state.jobs[2].end, None, "the example run was left alone");
    engine.db.execute_batch("CREATE TEMP VIEW job_input AS SELECT * FROM unexpected_read").unwrap();
    engine.pulse().unwrap();
    ask(&mut engine, Pause { paused: true });
    let paused = state(ask(&mut engine, Request::State));
    assert_eq!(paused.jobs[3].start, None);
    assert_eq!(paused.jobs[3].why, "The queue is paused.");
}

#[test]
fn retries_raise_the_booking_or_leave_the_gpu_free() {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO job_input(job_id, class, java_io, patterns) VALUES ('J2.3', 'Clip.class', 0, '[]');
         INSERT INTO attempt(job_id, number, machine_id, why, cores, memory_mb, memory_from, gpu,
                             started_at, ended_at, requeued_why, request_mb)
         VALUES ('J2.3', 1, 'win', 'free', 4, 16384, 'test', 1, 1, 2, 'GPU memory', NULL),
                ('J2.3', 2, 'win', 'free', 4, 16384, 'test', 0, 3, 4, 'no room', 20480),
                ('J2.3', 3, 'win', 'free', 4, 26624, 'test', 0, 5, 6, 'out of memory', NULL);",
    )
    .unwrap();
    let inputs = planning::inputs(&db).unwrap();
    let demand = &inputs.jobs["J2.3"];
    assert!(demand.gpu_failed);
    assert_eq!(demand.cpu.gb, 39);
}

const MAX_PENDING_CHECKS: u64 = 128;

#[test]
fn a_burst_waits_for_preparation_without_blocking_pause() {
    check_preparation_burst(33);
}

#[test]
fn a_full_preparation_queue_refuses_only_excess_work_and_recovers() {
    check_preparation_burst(MAX_PENDING_CHECKS);
}

fn check_preparation_burst(count: u64) {
    let home = tempfile::tempdir().unwrap();
    let log = Log::of(home.path());
    let mut engine = Engine::load(example::database(), Computer::read().unwrap()).unwrap();
    let (updates, inbox) = channel();
    let pool = Pool::new(updates);
    let mut release = vec![];
    for _ in 0..2 {
        let (began, ready) = channel();
        let (go, wait) = sync_channel::<()>(0);
        release.push(go);
        pool.schedule(move || {
            let _ = began.send(());
            let _ = wait.recv_timeout(Duration::from_secs(30));
        })
        .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    let submit = |engine: &mut Engine, request| {
        let (answer, reply) = channel();
        let call = Call { who: "owner".into(), command: None, request };
        engine.handle(Order::Ask { call, answer, intake: Default::default() }, &pool, &log, |_| None).unwrap();
        reply
    };
    let measure = |unknowns| work(Action::Measure(Measure::Unknowns { unknowns, kind: ModelKind::Sweep })).into();
    let pending: Vec<_> =
        (200_000..200_000 + count).map(|unknowns| (unknowns, submit(&mut engine, measure(unknowns)))).collect();
    if count == MAX_PENDING_CHECKS {
        let overflow = submit(&mut engine, measure(300_000));
        assert!(matches!(overflow.try_recv(), Ok(Answer::Refused { message }) if message.contains("Too many pending")));
    }
    let paused = submit(&mut engine, Pause { paused: true }.into());
    assert!(matches!(paused.try_recv(), Ok(Answer::Done { .. })));
    for (_, reply) in &pending {
        assert_eq!(reply.try_recv(), Err(TryRecvError::Empty));
    }
    let complete = |engine: &mut Engine, unknowns: u64, reply: Receiver<Answer>| {
        let completed = inbox.recv_timeout(Duration::from_secs(5)).unwrap();
        engine.handle(completed, &pool, &log, |_| None).unwrap();
        let Answer::Report(report) = reply.try_recv().unwrap() else { panic!("no estimate") };
        assert_eq!(report.data["unknowns"], unknowns);
    };
    // With one worker available, replies must follow the order of the requests.
    release.pop().unwrap().send(()).unwrap();
    for (unknowns, reply) in pending {
        complete(&mut engine, unknowns, reply);
    }
    release.pop().unwrap().send(()).unwrap();
    let retried = submit(&mut engine, measure(300_000));
    complete(&mut engine, 300_000, retried);
    assert!(state(ask(&mut engine, Request::State)).paused);
}

#[test]
fn an_explicit_home_replaces_the_old_default_job_folder() {
    let home = tempfile::tempdir().unwrap();
    if std::env::var_os("COMSOLQ_HOME").is_none() {
        // No process-wide environment changes in a parallel test.
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "engine::tests::an_explicit_home_replaces_the_old_default_job_folder"])
            .env("COMSOLQ_HOME", home.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let engine = Engine::open(home.path()).unwrap();
    engine.db.execute("UPDATE machine SET job_folder = 'outside'", []).unwrap();
    drop(engine);
    let engine = Engine::open(home.path()).unwrap();
    let folder = Path::new(&engine.state.machines[0].folder);
    assert_eq!(folder.file_name().unwrap(), "jobs");
    assert_eq!(folder.parent().unwrap().canonicalize().unwrap(), home.path().canonicalize().unwrap());
    let nested = folder.with_file_name("storage").join("custom");
    std::fs::create_dir_all(&nested).unwrap();
    engine.db.execute("UPDATE machine SET job_folder=?", [nested.to_str()]).unwrap();
    drop(engine);
    let engine = Engine::open(home.path()).unwrap();
    assert_eq!(Path::new(&engine.state.machines[0].folder), nested);
}

#[test]
fn machine_edits_reach_watchers_only_after_the_worker_finishes() {
    let home = tempfile::tempdir().unwrap();
    let log = Log::of(home.path());
    let mut engine = Engine::load(example::database(), Computer::read().unwrap()).unwrap();
    let (updates, inbox) = channel();
    let pool = Pool::new(updates);
    let (states, news) = sync_channel(1);
    engine.watch(states).unwrap();
    let mut snapshot = observer(&news);
    let mut next = || snapshot().machines[0].name.clone();
    assert_eq!(next(), "Windows");
    for dry_run in [true, false] {
        let mut request = work(Action::Machine(work::Machine::Edit {
            machine: "win".into(),
            name: Some("Computer".into()),
            address: None,
            comsol: None,
            folder: None,
            limits: Change::default(),
        }));
        request.context.dry_run = dry_run;
        let call = Call { who: "owner".into(), command: None, request: request.into() };
        let (answer, reply) = channel();
        engine.handle(Order::Ask { call, answer, intake: Default::default() }, &pool, &log, |_| None).unwrap();
        assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
        let completed = inbox.recv_timeout(Duration::from_secs(5)).unwrap();
        engine.handle(completed, &pool, &log, |_| None).unwrap();
        let result = reply.try_recv().unwrap();
        assert!(matches!(result, Answer::Report(_)), "{result:?}");
        if dry_run {
            assert_eq!(news.try_recv(), Err(TryRecvError::Empty));
        } else {
            assert_eq!(next(), "Computer");
        }
    }
}

#[test]
fn earlier_commit_requests_never_reject_a_waiting_run() -> Result<()> {
    for (script, gpu, rejected) in
        [("Clip.java", false, false), ("Clip.java", true, false), ("Other.java", false, false)]
    {
        let mut db = example::database();
        db.execute_batch(
            "INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','Clip.class',0,'[]');
            UPDATE job SET asked_gpu=0 WHERE id='J2.3'",
        )?;
        db.execute("UPDATE job SET script=? WHERE id='J2.1'", [script])?;
        db.execute("UPDATE attempt SET request_mb=65536,gpu=? WHERE job_id='J2.1'", [gpu])?;
        let state = State {
            jobs: queue::read(&db)?.jobs,
            machines: settings::read(&db, &Computer::read()?)?,
            ..State::default()
        };
        let inputs = planning::inputs(&db)?;
        assert_eq!(planning::oversized(&mut db, &state, &inputs)?, rejected);
        assert_eq!(
            db.query_row("SELECT state='failed' FROM job WHERE id='J2.3'", [], |r| r.get::<_, bool>(0))?,
            rejected
        );
        assert_eq!(db.query_row("SELECT count(*) FROM attempt WHERE job_id='J2.3'", [], |r| r.get::<_, u32>(0))?, 0);
    }
    Ok(())
}

#[test]
fn repeated_commit_requeues_leave_room_for_other_work_and_do_not_grow_ram() -> Result<()> {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','Clip.class',0,'[]');
         UPDATE job SET asked_memory_mb=4096, asked_gpu=0 WHERE id='J2.3';
         INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,
                 started_at,ended_at,requeued_why,request_mb,request_ram_mb,peak_memory_mb,commit_retry_mb)
         VALUES ('J2.3',1,'win','test',1,4096,'test',0,1,2,'no room',8500,8500,1500,8500),
                ('J2.3',2,'win','test',1,4096,'test',0,3,4,'no room',9000,9000,1600,9000);",
    )?;
    let mut inputs = planning::inputs(&db)?;
    let need = inputs.jobs["J2.3"].estimate("win", false);
    assert_eq!(need.needed_gb, 0);
    assert_eq!(need.commit_mb(4, None), 9001);
    let mut state = State {
        jobs: queue::read(&db)?.jobs,
        machines: settings::read(&db, &Computer::read()?)?,
        ..Default::default()
    };
    state.machines[0].disk = 100.;
    state.machines[0].memory_limit = 12;
    state.machines[0].comsol = "bin".into();
    state.machines[0].others = Default::default();
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(8.);
    for _ in 0..100 {
        state.now += 60.;
        assert!(planning::plan(&mut state, &inputs).starts.is_empty());
    }
    inputs.machines.get_mut("win").unwrap().commit_gb = Some(9.);
    assert_eq!(planning::plan(&mut state, &inputs).starts[0].memory, 4);
    db.execute(
        "UPDATE attempt SET requeued_why='out of memory',commit_retry_mb=10400 WHERE job_id='J2.3' AND number=2",
        [],
    )?;
    let retry = planning::inputs(&db)?;
    let demand = &retry.jobs["J2.3"];
    assert_eq!(demand.estimate("win", false).commit_mb(4, None), 10400);
    assert_eq!(demand.estimate("win", false).needed_gb, 0);
    assert_eq!(demand.estimate("other", false).commit_mb(4, None), 4096);
    Ok(())
}

#[test]
fn only_complete_matching_runs_calibrate_each_machine() -> Result<()> {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','Clip.class',0,'[]');
         UPDATE attempt SET peak_memory_mb=1434,peak_reserved_mb=6675 WHERE id=2;",
    )?;
    let estimate = || -> Result<_> { Ok(planning::inputs(&db)?.jobs["J2.3"].estimate("win", false).clone()) };
    assert_eq!(estimate()?.gb, 2);
    assert_eq!(planning::inputs(&db)?.jobs["J2.3"].estimate("mac", false).gb, 16);
    db.execute_batch(
        "INSERT INTO project_registry(id,code,name) VALUES(1,'SC','snap-clip');
         INSERT INTO experiment(id,project_id,round,task,parameter_set,task_key,input_signature)
         VALUES(1,1,1,1,1,'fast','one'),(2,1,1,2,1,'slow','two'),(3,1,1,1,2,'fast','three');
         UPDATE job SET experiment_id=1 WHERE id='J2.1';
         UPDATE job SET experiment_id=2 WHERE id='J2.3';",
    )?;
    assert_eq!(estimate()?.gb, 16);
    db.execute("UPDATE job SET experiment_id=3 WHERE id='J2.3'", [])?;
    assert_eq!(estimate()?.gb, 2);
    for field in
        ["stage='run'", "percent=99", "steps_done=9", "ended_at=started_at+400", "requeued_why='restart'", "gpu=1"]
    {
        db.execute_batch("SAVEPOINT truncated")?;
        db.execute(&format!("UPDATE attempt SET {field} WHERE id=2"), [])?;
        assert_eq!(estimate()?.gb, 16, "{field}");
        db.execute_batch("ROLLBACK TO truncated; RELEASE truncated")?;
    }
    db.execute_batch(
        "UPDATE job SET state='failed',error_title='failed',ended_at=90000 WHERE id='J2.2';
         UPDATE attempt SET peak_memory_mb=48000,stage='check',percent=100,steps_done=10,ended_at=90000 WHERE id=3;",
    )?;
    assert_eq!(estimate()?.gb, 2);
    Ok(())
}

#[test]
fn python_trials_require_matching_originals_and_completed_work() -> Result<()> {
    let db = example::database();
    db.execute_batch(
        r#"INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','fit.py',0,'[]');
         INSERT INTO project_registry(id,code,name) VALUES(1,'SC','snap-clip');
         INSERT INTO experiment(id,project_id,round,task,parameter_set,task_key,input_signature)
         VALUES(1,1,1,1,1,'fit','one'),(2,1,1,1,2,'fit','two'),(3,1,1,1,3,'fit','three');
         UPDATE job SET python='{"environment":"science"}',script='fit.py',kind='sweep',gpu_able=0,
          experiment_id=CASE id WHEN 'J1' THEN 1 WHEN 'J2.1' THEN 2 ELSE 3 END WHERE id<>'J2.2';
         UPDATE file SET path='fit.py',sha256=lower(hex(zeroblob(32))) WHERE category='original';
         UPDATE attempt SET peak_memory_mb=3141,cpu_seconds=24,exit_code=0 WHERE id=1;
         UPDATE attempt SET peak_memory_mb=689,cpu_seconds=4,exit_code=0 WHERE id=2;"#,
    )?;
    let estimate = || -> Result<_> { Ok(planning::inputs(&db)?.jobs["J2.3"].estimate("win", false).gb) };
    assert_eq!(estimate()?, 4);
    for change in [
        "UPDATE file SET sha256=printf('%064d',1) WHERE submission_id=1 AND category='original'",
        "UPDATE job SET python='{}' WHERE id='J1'",
        "UPDATE attempt SET cpu_seconds=1.1 WHERE id=1",
        "UPDATE attempt SET exit_code=1 WHERE id=1",
        "UPDATE job SET asked_cores=4 WHERE id='J2.3'",
    ] {
        db.execute_batch("SAVEPOINT mismatch")?;
        db.execute(change, [])?;
        assert_eq!(estimate()?, if change.contains("asked_cores") { 1 } else { 2 }, "{change}");
        db.execute_batch("ROLLBACK TO mismatch; RELEASE mismatch")?;
    }
    Ok(())
}
