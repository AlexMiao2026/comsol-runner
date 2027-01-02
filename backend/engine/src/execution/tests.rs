use super::*;

#[path = "cutoff_tests.rs"]
mod cutoff_tests;
#[path = "python_tests.rs"]
mod python_tests;
#[path = "remote_tests.rs"]
mod remote_tests;
use crate::shared::example;
use comsolq_engine::runs::logs::Progress;
use comsolq_engine::runs::worker::{Artifact, Event};
use serde_json::Value;
use std::fs;

#[test]
fn replay_and_production_never_share_checked_work() {
    let db = example::database();
    check_mode(&db, true).unwrap();
    check_mode(&db, true).unwrap();
    assert!(check_mode(&db, false).is_err());
    let db = checked();
    assert!(check_mode(&db, true).is_err());
    check_mode(&db, false).unwrap();
}

fn checked() -> Connection {
    let db = example::database();
    db.execute_batch(
        r#"INSERT INTO job_input(job_id,class,java_io,patterns)
           VALUES ('J2.3','Clip.class',0,'["force.csv"]')"#,
    )
    .unwrap();
    db
}

fn start() -> Start {
    Start {
        id: "J2.3".into(),
        machine: "win".into(),
        cores: 2,
        memory: 8,
        gpu: false,
        end: 100.,
        memory_from: "earlier runs".into(),
    }
}

#[test]
fn a_pair_can_run_together_but_auto_cannot_take_the_same_computer() -> Result<()> {
    let mut db = checked();
    let spec = comsolq_shared::experiment::ExperimentSpec {
        code: "SC".into(),
        name: "snap-clip".into(),
        round: 8,
        ..Default::default()
    };
    let experiment = crate::experiments::resolve(&db, &spec, "inputs")?;
    db.execute_batch(
        "INSERT INTO machine (id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES ('mac','Mac','helper','comsol','jobs','macOS','chip',8,16384,8,16384);
         INSERT INTO setting VALUES ('helper:mac','test');
         UPDATE job SET asked_machine='win' WHERE id='J2.2';",
    )?;
    db.execute("UPDATE job SET experiment_id=?,fingerprint='f4' WHERE id IN ('J2.2','J2.3')", [experiment])?;
    assert!(launch::reserve(&mut db, &start(), "Free.", None, None, None)?.is_none());
    let mac = Start { machine: "mac".into(), ..start() };
    let run = launch::reserve(&mut db, &mac, "Free.", None, None, Some("helper"))?.unwrap();
    assert_eq!(run.spec.display_id.as_deref(), Some("SC8.1.1-M"));
    assert_eq!(run.spec.id, "J2.3");
    crate::experiments::set_machine(&db, "mac", "M2")?;
    let recovered = launch::resume(&db, run.attempt)?;
    assert_eq!(recovered.spec.display_id, run.spec.display_id);
    assert_eq!(recovered.spec.group, run.spec.group);
    let text: String = db.query_row("SELECT text FROM event WHERE kind='started'", [], |row| row.get(0))?;
    assert!(text.contains("[SC8.1.1-M] [J2.3] [Attempt 1]"));
    Ok(())
}

#[test]
fn reservation_requires_a_checked_local_waiting_job() -> Result<()> {
    let mut db = example::database();
    let reserve = |db: &mut Connection| launch::reserve(db, &start(), "Free.", None, None, None);
    assert!(reserve(&mut db)?.is_none());
    let mut db = checked();
    db.execute_batch("UPDATE machine SET address='remote'")?;
    assert!(reserve(&mut db)?.is_none());
    db.execute_batch("UPDATE machine SET address=NULL; INSERT INTO setting VALUES ('queue_paused_by','owner')")?;
    assert!(reserve(&mut db)?.is_none());
    db.execute_batch("DELETE FROM setting; UPDATE job SET paused_by='owner' WHERE id='J2.3'")?;
    assert!(reserve(&mut db)?.is_none());
    db.execute_batch(
        "UPDATE job SET paused_by=NULL; UPDATE job SET latest=0,state='stopping',fingerprint='f4' WHERE id='J2.2'",
    )?;
    assert!(reserve(&mut db)?.is_none(), "its superseded run is still using the computer");
    db.execute_batch(
        "UPDATE attempt SET ended_at=99000 WHERE job_id='J2.2';
                      UPDATE job SET state='stopped',ended_at=99000 WHERE id='J2.2'",
    )?;
    let run = reserve(&mut db)?.unwrap();
    assert_eq!(run.spec.params[0], ("gap".into(), "0.8[mm]".into()));
    assert!(run.spec.work.ends_with("other/J2.3/attempt-1"));
    assert!(run.spec.resume.is_none());
    assert!(reserve(&mut db)?.is_none());
    let recovered = launch::recover(&db)?.pop().unwrap();
    assert_eq!(recovered.spec.group, run.spec.group);
    assert_eq!(recovered.spec.resume, Some((0, 0)));
    let update = Update::Event(Event::Started { pid: 125, created: 123456789012345 });
    events::save(&mut db, run.attempt, &update)?;
    let recovered = launch::recover(&db)?.pop().unwrap();
    assert_eq!(recovered.spec.resume, Some((125, 123456789012345)));
    Ok(())
}

#[test]
fn controls_follow_a_replaced_job_and_escalate_once() -> Result<()> {
    let mut db = checked();
    let attempt = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap().attempt;
    let (controls, rx) = mpsc::channel();
    let mut workers = Workers::default();
    workers.active.insert(attempt, Active { controls, keep: false, stop: None, monitor: Monitor::default() });
    db.execute_batch("UPDATE job SET keep_model=1 WHERE id='J2.3'")?;
    workers.signal(&db)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Keep(true))));
    db.execute_batch("UPDATE job SET latest=0,state='stopping' WHERE id='J2.3'")?;
    workers.signal(&db)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(false))));
    assert!(matches!(rx.try_recv(), Ok(Control::Stop)));
    db.execute_batch("UPDATE job_input SET force_stop=1 WHERE job_id='J2.3'")?;
    workers.signal(&db)?;
    workers.signal(&db)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Kill)));
    assert!(rx.try_recv().is_err());
    assert_eq!(launch::recover(&db)?.pop().unwrap().stop, Some(true));
    Ok(())
}

fn progress(done: u32, percent: u8) -> Update {
    let mut p = Progress::default();
    p.started = true;
    p.done = done;
    p.total = Some(10);
    p.peak_memory_mb = u64::from(done) * 100;
    p.unknowns = Some(u64::from(done) * 1024);
    Update::Event(Event::Progress { progress: Box::new(p), percent: Some(percent) })
}

fn completed_siblings() -> Result<Connection> {
    let db = checked();
    db.execute_batch(
        "UPDATE attempt SET ended_at=99000 WHERE job_id='J2.2';
                      UPDATE job SET state='done',ended_at=99000 WHERE id='J2.2'",
    )?;
    Ok(db)
}

#[test]
fn local_step_uses_worker_time_even_when_the_queue_is_busy() -> Result<()> {
    let mut db = completed_siblings()?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let attempt = run.attempt;
    let (controls, _rx) = mpsc::channel();
    let mut workers = Workers::default();
    let mut notice = Notice::local(attempt, progress(1, 10));
    notice.observed_at = run.monitor.started + 12345;
    workers.active.insert(attempt, Active { controls, keep: false, stop: None, monitor: run.monitor });
    workers.update(&mut db, &notice)?;
    let end: i64 = db.query_row("SELECT ended_at FROM step WHERE attempt_id=?", [attempt], |r| r.get(0))?;
    assert_eq!(end, notice.observed_at);
    Ok(())
}

#[test]
fn only_checked_output_finishes_progress_and_old_events_have_no_effect() -> Result<()> {
    let mut db = completed_siblings()?;
    let attempt = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap().attempt;
    for update in [progress(8, 80), progress(3, 30), progress(10, 100), Update::Event(Event::Collecting)] {
        events::save(&mut db, attempt, &update)?;
    }
    let view = |db: &Connection| {
        db.query_row("SELECT stage,steps_done,percent,peak_memory_mb FROM attempt WHERE id=?", [attempt], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?, r.get::<_, u8>(2)?, r.get::<_, u32>(3)?))
        })
    };
    assert_eq!(view(&db)?, ("collect".into(), 10, 99, 1000));
    let end = Update::End(End {
        exit: Some(0),
        files: vec![Artifact {
            category: "results".into(),
            path: "J2.3/force.csv".into(),
            bytes: 12,
            sha256: Some("hash".into()),
            problem: None,
        }],
        ..End::default()
    });
    db.execute_batch("CREATE TEMP TRIGGER refuse BEFORE INSERT ON message BEGIN SELECT raise(ABORT,'test'); END")?;
    assert!(events::save(&mut db, attempt, &end).is_err());
    assert_eq!(view(&db)?, ("collect".into(), 10, 99, 1000));
    assert_eq!(launch::recover(&db)?.len(), 1);
    db.execute_batch("DROP TRIGGER refuse")?;
    assert!(matches!(events::save(&mut db, attempt, &end)?, Change::Ended));
    assert!(matches!(events::save(&mut db, attempt, &end)?, Change::None));
    assert!(matches!(events::save(&mut db, attempt, &progress(1, 10))?, Change::None));
    assert_eq!(view(&db)?, ("check".into(), 10, 100, 1000));
    assert!(launch::recover(&db)?.is_empty());
    assert_eq!(db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, u32>(0))?, 1);
    Ok(())
}

#[test]
fn a_late_manifest_write_cannot_hide_a_new_failure_or_its_files() -> Result<()> {
    let mut db = completed_siblings()?;
    db.execute("UPDATE job SET retry_limit=0 WHERE id='J2.3'", [])?;
    let root = tempfile::tempdir()?;
    let folder = root.path().canonicalize()?.join("J2");
    fs::create_dir(&folder)?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
    manifest::register(&db)?;
    let attempt = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap().attempt;
    let first = manifest::next(&db)?.unwrap();
    let output = |path: &str, hash: Option<String>| Artifact {
        category: "results".into(),
        path: path.into(),
        bytes: 0,
        sha256: hash,
        problem: Some("No data.".into()),
    };
    let end = Update::End(End {
        exit: Some(0),
        files: vec![output("J2.3/force.csv", None), output("J2.3/blank.csv", Some("hash".into()))],
        ..End::default()
    });
    events::save(&mut db, attempt, &end)?;
    first.save().acknowledge(&db)?;
    manifest::next(&db)?.unwrap().save().acknowledge(&db)?;
    assert!(manifest::next(&db)?.is_none());
    let json: Value = serde_json::from_slice(&fs::read(folder.join("job.json"))?)?;
    let job = &json["jobs"][2];
    assert_eq!(job["state"], "failed");
    assert_eq!(job["params"]["gap"], "0.8[mm]");
    assert_eq!(job["attempts"][0]["exitCode"], 0);
    let files = json["files"].as_array().unwrap();
    assert!(files.iter().any(|file| file["state"] == "bad" && file["sha256"] == "hash"));
    assert!(files.iter().any(|file| file["state"] == "missing" && file["bytes"].is_null()));
    Ok(())
}

#[test]
fn a_manifest_preserves_the_computer_used_by_each_attempt() -> Result<()> {
    let mut db = completed_siblings()?;
    let root = tempfile::tempdir()?;
    let folder = root.path().canonicalize()?.join("J2");
    fs::create_dir(&folder)?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
    let spec = comsolq_shared::experiment::ExperimentSpec {
        code: "SC".into(),
        name: "snap-clip".into(),
        round: 8,
        ..Default::default()
    };
    let experiment = crate::experiments::resolve(&db, &spec, "inputs")?;
    db.execute("UPDATE job SET experiment_id=? WHERE id='J2.3'", [experiment])?;
    manifest::register(&db)?;
    let first = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    db.execute("UPDATE attempt SET ended_at=started_at,requeued_why='no room' WHERE id=?", [first.attempt])?;
    db.execute_batch("UPDATE job SET state='waiting' WHERE id='J2.3'")?;
    crate::experiments::set_machine(&db, "win", "W2")?;
    let second = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    assert_eq!(second.spec.display_id.as_deref(), Some("SC8.1.1-W2"));
    manifest::next(&db)?.unwrap().save().acknowledge(&db)?;
    let json: Value = serde_json::from_slice(&fs::read(folder.join("job.json"))?)?;
    assert!(json["jobs"][0].get("experiment").is_none());
    let job = &json["jobs"][2];
    assert_eq!(job["experiment"]["id"], "SC8.1.1");
    assert_eq!(job["id"], "J2.3");
    assert_eq!(job["displayId"], "SC8.1.1-W2");
    let attempts = job["attempts"].as_array().unwrap();
    assert!(attempts.iter().any(|a| a["number"] == 1 && a["displayId"] == "SC8.1.1-W"));
    assert!(attempts.iter().any(|a| a["number"] == 2 && a["displayId"] == "SC8.1.1-W2"));
    Ok(())
}

#[test]
fn a_detached_controller_keeps_its_booking_and_retries_only_recovery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = completed_siblings()?;
    let folder = root.path().canonicalize()?.join("J2");
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let attempt = run.attempt;
    let mut workers = Workers::default();
    let (controls, _rx) = mpsc::channel();
    workers.active.insert(attempt, Active { controls, keep: false, stop: None, monitor: run.monitor });
    let update = Update::outcome(Err(RunError::Unconfirmed("The worker lost its identity.".into())));
    let detached = Notice::local(attempt, update);
    assert!(!detached.can_batch());
    workers.update(&mut db, &detached)?;
    assert!(workers.busy());
    assert!(workers.active[&attempt].monitor.retry_at.is_some());
    assert_eq!(workers.active[&attempt].monitor.retry_delay, Duration::from_secs(1));
    workers.reattach(&db, |_| panic!("Retried during backoff."))?;
    db.execute("UPDATE job SET state='stopping' WHERE id='J2.3'", [])?;
    workers.active.get_mut(&attempt).unwrap().monitor.retry_at = Some(Instant::now());
    let (tx, rx) = mpsc::channel();
    workers.reattach(&db, move |notice| tx.send(notice).is_ok())?;
    // A missing folder cannot establish what happened to the original worker.
    let issue = rx.recv_timeout(Duration::from_secs(5))?;
    assert!(matches!(issue.update, Update::Unconfirmed { detached: true, .. }), "{:?}", issue.update);
    workers.update(&mut db, &issue)?;
    assert_eq!(workers.active[&attempt].monitor.retry_delay, Duration::from_secs(2));
    let pending = launch::recover(&db)?.pop().unwrap();
    assert_eq!(pending.spec.group, run.spec.group);
    assert_eq!(pending.stop, Some(false));
    assert!(workers.busy());
    assert_eq!(db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, i64>(0))?, 0);
    Ok(())
}

#[test]
fn a_rejoined_worker_does_not_confirm_a_pending_stop_with_usage() -> Result<()> {
    let mut db = completed_siblings()?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let attempt = run.attempt;
    db.execute("UPDATE job SET state='stopping' WHERE id='J2.3'", [])?;
    let (controls, _rx) = mpsc::channel();
    let mut workers = Workers::default();
    workers.active.insert(attempt, Active { controls, keep: false, stop: Some(false), monitor: run.monitor });
    let failure = Notice::local(attempt, Update::outcome(Err(RunError::Unconfirmed("Cannot write the stop.".into()))));
    for seconds in [1, 2, 4, 8, 16, 32, 60, 60] {
        for event in [Event::Started { pid: 12, created: 345 }, Event::Usage(worker::Sample::default())] {
            workers.update(&mut db, &Notice::local(attempt, Update::Event(event)))?;
        }
        workers.update(&mut db, &failure)?;
        assert_eq!(workers.active[&attempt].monitor.retry_delay, Duration::from_secs(seconds));
    }
    let warnings = db.query_row(
        "SELECT count(*) FROM event WHERE kind='warning' AND text LIKE '%Cannot write the stop.%'",
        [],
        |r| r.get::<_, u32>(0),
    )?;
    assert_eq!(warnings, 1);
    Ok(())
}

#[test]
fn windows_receive_independent_progress_while_the_writer_is_blocked() -> Result<()> {
    use crate::shared::seconds;
    use comsolq_shared::{Answer, queue::JobState};
    let mut db = completed_siblings()?;
    let mut state = State { jobs: crate::queue::read(&db)?.jobs, ..Default::default() };
    let readings = live::Readings::default();
    let start = now();
    for job in &mut state.jobs[..2] {
        job.state = JobState::Running;
        job.start = Some(seconds(start));
        job.percent = 0;
        job.step.done = 0;
        job.paused = false;
        job.stage = crate::queue::BUILDING.into();
    }
    let first = readings.register(&state.jobs[0].id, start);
    let second = readings.register(&state.jobs[1].id, start);
    let (output, replies) = mpsc::sync_channel(1);
    let tx = readings.subscribe(output)?;
    tx.send(Answer::State(Box::new(state.clone())))?;
    let receive = || replies.recv_timeout(Duration::from_secs(3));
    assert!(matches!(receive()?, Answer::State(_)));
    let write = db.transaction()?;
    first.observe(&progress(2, 20), start);
    second.observe(&progress(5, 50), start);
    let Answer::Pulse(delta) = receive()? else { panic!() };
    delta.apply(&mut state);
    assert_eq!((state.jobs[0].percent, state.jobs[1].percent), (20, 50));
    assert!(state.jobs[0].stage.is_empty());
    second.observe(&progress(10, 100), start);
    let Answer::Pulse(delta) = receive()? else { panic!() };
    assert_eq!(delta.jobs.len(), 1);
    delta.apply(&mut state);
    assert_eq!(state.jobs[1].percent, 99);
    write.rollback()?;
    state.jobs[0].start = Some(seconds(start + 1));
    state.jobs[0].percent = 0;
    state.jobs[1].state = JobState::Done;
    state.jobs[1].percent = 100;
    tx.send(Answer::State(Box::new(state)))?;
    let Answer::State(after) = receive()? else { panic!() };
    assert_eq!((after.jobs[0].percent, after.jobs[1].percent), (0, 100));
    drop(tx);
    assert!(matches!(receive(), Err(mpsc::RecvTimeoutError::Disconnected)));
    Ok(())
}
