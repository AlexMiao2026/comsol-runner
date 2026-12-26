use super::super::*;
use crate::shared::{example, now};
use comsolq_engine::{
    memory::Room,
    runs::{logs::Progress, worker::Sample},
};
use std::time::{Duration, Instant};

fn start(db: &mut Connection, gpu: bool) -> Result<Run> {
    let request = Start {
        id: "J2.3".into(),
        machine: "win".into(),
        cores: 2,
        memory: 8,
        gpu,
        end: 100.,
        memory_from: "test".into(),
    };
    Ok(launch::reserve(db, &request, "Free.", None, gpu.then_some(4000), None)?.unwrap())
}

fn database() -> Result<Connection> {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','Clip.class',0,'[]');
         UPDATE attempt SET ended_at=99000 WHERE job_id='J2.2';
         UPDATE job SET state='done',ended_at=99000 WHERE id='J2.2';",
    )?;
    Ok(db)
}

fn active(run: Run) -> (Active, mpsc::Receiver<Control>) {
    let (controls, receive) = mpsc::channel();
    (Active { controls, keep: false, stop: None, monitor: run.monitor }, receive)
}

fn room() -> Room {
    Room { here: 16, largest: 52, floor: 0, starts_here: 1 }
}

#[test]
fn requests_keep_gpu_commit_separate_and_recovery_retains_peaks() -> Result<()> {
    let mut db = database()?;
    let run = start(&mut db, true)?;
    let attempt = run.attempt;
    let (mut a, rx) = active(run);
    let card = a.monitor.gpu(Some(12 * 1024 + 4000));
    let sample = Sample {
        memory_mb: 2000,
        reserved_mb: Some(16 * 1024),
        request_mb: Some(16 * 1024),
        cap_mb: Some(26000),
        ..Sample::default()
    };
    a.monitor.usage(&mut db, attempt, &sample, card, Instant::now())?;
    let job = crate::queue::read(&db)?.jobs.pop().unwrap();
    assert!(a.evaluate(&mut db, attempt, &job, room(), false, true)?);
    assert!(rx.try_recv().is_err());
    let amounts = db.query_row(
        "SELECT memory_mb,request_mb,request_ram_mb,peak_gpu_memory_mb FROM attempt WHERE id=?",
        [attempt],
        |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?, r.get::<_, u32>(2)?, r.get::<_, u32>(3)?)),
    )?;
    assert_eq!(amounts, (6144, 16384, 4096, 12288));
    let resumed = launch::recover(&db)?.pop().unwrap().monitor;
    assert_eq!((resumed.request, resumed.peak_ram, resumed.peak_commit), (16384, 2000, 16384));
    assert!(resumed.sample.is_none());
    Ok(())
}

#[test]
fn oversized_notice_preserves_the_measured_request_or_lower_bound_and_original_limit() -> Result<()> {
    for request_mb in [Some(62 * 1024), Some(12 * 1024), None] {
        let mut db = database()?;
        let run = start(&mut db, false)?;
        let attempt = run.attempt;
        let (mut active, rx) = active(run);
        let sample = Sample { memory_mb: 54 * 1024, request_mb, ..Sample::default() };
        active.monitor.usage(&mut db, attempt, &sample, None, Instant::now())?;
        let job = crate::queue::read(&db)?.jobs.pop().unwrap();
        assert!(active.evaluate(&mut db, attempt, &job, room(), false, true)?);
        assert!(matches!(rx.try_recv(), Ok(Control::Kill)));
        db.execute("UPDATE machine SET memory_limit_mb=32768", [])?;
        let end = Update::End(End { stopped: true, error: Some("hostile log".into()), ..End::default() });
        events::save(&mut db, attempt, &end)?;
        let mail: String = db.query_row("SELECT text FROM message WHERE kind='ended'", [], |r| r.get(0))?;
        let job = crate::queue::read(&db)?.jobs.pop().unwrap();
        for text in [&mail, &job.error] {
            assert!(text.contains("52 GB"), "{text}");
            assert!(text.contains("Stage: start."), "{text}");
            assert!(!text.contains("hostile") && !text.contains("limit_gb"));
            if let Some(request) = request_mb {
                assert!(text.contains(&format!("solver requested {} GB", request / 1024)), "{text}");
            } else {
                assert!(!text.contains("requested"));
            }
            assert_eq!(text.contains("at least 54 GB"), request_mb.unwrap_or_default() < 54 * 1024);
        }
    }
    Ok(())
}

#[test]
fn refused_allocation_is_a_lower_bound_not_a_solver_request() -> Result<()> {
    let mut db = database()?;
    let attempt = start(&mut db, false)?.attempt;
    db.execute("UPDATE attempt SET memory_most_mb=53248,peak_reserved_mb=53248 WHERE id=?", [attempt])?;
    let end = Update::End(End { error: Some("Out of memory. hostile log".into()), ..End::default() });
    events::save(&mut db, attempt, &end)?;
    let text: String = db.query_row("SELECT text FROM message WHERE kind='ended'", [], |r| r.get(0))?;
    assert!(text.contains("52 GB limit") && text.contains("needed more"), "{text}");
    assert!(!text.contains("hostile") && !text.contains("requested"));
    Ok(())
}

#[test]
fn preemption_survives_restart_and_the_owner_can_still_stop() -> Result<()> {
    for owner in [false, true] {
        let mut db = database()?;
        let run = start(&mut db, false)?;
        let attempt = run.attempt;
        let (mut a, rx) = active(run);
        let sample = Sample { memory_mb: 3000, reserved_mb: Some(17000), request_mb: Some(17000), ..Sample::default() };
        a.monitor.usage(&mut db, attempt, &sample, None, Instant::now())?;
        let job = crate::queue::read(&db)?.jobs.pop().unwrap();
        assert!(a.evaluate(&mut db, attempt, &job, room(), true, false)?);
        assert!(matches!(rx.try_recv(), Ok(Control::Kill)));
        assert!(launch::recover(&db)?.pop().unwrap().monitor.pressure_stop);
        if owner {
            db.execute("UPDATE job SET state='stopping' WHERE id='J2.3'", [])?;
        }
        let end = Update::End(End { stopped: true, ..End::default() });
        events::save(&mut db, attempt, &end)?;
        assert!(matches!(events::save(&mut db, attempt, &end)?, Change::None));
        let state = db.query_row("SELECT state FROM job WHERE id='J2.3'", [], |r| r.get::<_, String>(0))?;
        assert_eq!(state, if owner { "stopped" } else { "waiting" });
        assert_eq!(db.query_row("SELECT count(*) FROM message", [], |r| r.get::<_, u32>(0))?, u32::from(owner));
    }
    Ok(())
}

#[test]
fn small_overruns_still_raise_the_booking_without_warning() -> Result<()> {
    for (extra_mb, warnings) in [(819, 0), (1024, 0), (1025, 1)] {
        let mut db = database()?;
        let run = start(&mut db, false)?;
        let attempt = run.attempt;
        let (mut active, controls) = active(run);
        active.monitor.first_over = true;
        let sample = Sample { memory_mb: 8 * 1024 + extra_mb, ..Sample::default() };
        active.monitor.usage(&mut db, attempt, &sample, None, Instant::now())?;
        let job = crate::queue::read(&db)?.jobs.pop().unwrap();
        assert!(active.evaluate(&mut db, attempt, &job, room(), false, true)?);
        let updated = crate::queue::read(&db)?.jobs.pop().unwrap();
        assert_eq!(updated.memory, Some(sample.memory_mb.div_ceil(1024) as u32));
        let count =
            db.query_row("SELECT count(*) FROM warning WHERE attempt_id=? AND code='memory'", [attempt], |r| {
                r.get::<_, u32>(0)
            })?;
        assert_eq!(count, warnings);
        assert!(controls.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn every_warning_is_recorded_once_and_freezing_waits_for_confirmation() -> Result<()> {
    let mut db = database()?;
    db.execute_batch(
        "UPDATE job SET setup='s2' WHERE id='J2.3'; UPDATE attempt SET gpu=1 WHERE id=2;
                      INSERT INTO step VALUES (2,1,41000,1.0,0)",
    )?;
    let run = start(&mut db, true)?;
    let attempt = run.attempt;
    let (mut a, rx) = active(run);
    a.monitor.started = now() - 2000;
    let tick = Instant::now();
    let mut sample = Sample { memory_mb: 1024, cap_mb: Some(10 * 1024), ..Sample::default() };
    for n in 0..=61 {
        a.monitor.usage(&mut db, attempt, &sample, None, tick + Duration::from_secs(n * 5))?;
    }
    let mut p = Progress::default();
    p.first_solve_over = true;
    p.done = 1;
    p.iterations = 15;
    p.on_disk = true;
    p.lines = 1;
    for _ in 0..2 {
        let log = Update::Event(Event::Progress { progress: Box::new(p.clone()), percent: None });
        events::save(&mut db, attempt, &log)?;
        let tx = db.transaction()?;
        a.monitor.progress(&tx, attempt, &p)?;
        tx.commit()?;
    }
    let mut job = crate::queue::read(&db)?.jobs.pop().unwrap();
    a.evaluate(&mut db, attempt, &job, room(), true, true)?;
    job = crate::queue::read(&db)?.jobs.pop().unwrap();
    sample.memory_mb = 9500;
    sample.cores = 2.;
    a.monitor.usage(&mut db, attempt, &sample, None, tick + Duration::from_secs(306))?;
    a.evaluate(&mut db, attempt, &job, room(), true, true)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(true))));
    assert_eq!(a.monitor.frozen_at, None);
    sample.frozen = true;
    a.monitor.usage(&mut db, attempt, &sample, None, tick + Duration::from_secs(307))?;
    job.paused = true;
    a.evaluate(&mut db, attempt, &job, room(), true, false)?;
    assert!(rx.try_recv().is_err());
    a.evaluate(&mut db, attempt, &job, room(), false, true)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(false))));
    sample.frozen = false;
    a.monitor.usage(&mut db, attempt, &sample, None, tick + Duration::from_secs(308))?;
    assert_eq!(a.monitor.frozen_at, None);
    let count = db.query_row("SELECT count(*) FROM warning WHERE attempt_id=?", [attempt], |r| r.get::<_, u32>(0))?;
    assert_eq!(count, 6);
    assert_eq!(db.query_row("SELECT count(*) FROM event WHERE kind='warning'", [], |r| r.get::<_, u32>(0))?, 6);
    Ok(())
}

#[test]
fn retries_are_bounded_and_a_required_gpu_is_never_dropped() -> Result<()> {
    for gpu in [None, Some(true), Some(false)] {
        let mut db = database()?;
        db.execute("UPDATE job SET asked_gpu=? WHERE id='J2.3'", [gpu])?;
        let error = if gpu == Some(false) { "Out of memory." } else { "CUDA_ERROR_OUT_OF_MEMORY" };
        let attempt = start(&mut db, gpu != Some(false))?.attempt;
        let end = Update::End(End { error: Some(error.into()), ..End::default() });
        events::save(&mut db, attempt, &end)?;
        let reason =
            db.query_row("SELECT requeued_why FROM attempt WHERE id=?", [attempt], |r| r.get::<_, Option<String>>(0))?;
        assert_eq!(
            reason.as_deref(),
            match gpu {
                None => Some("GPU memory"),
                Some(true) => None,
                Some(false) => Some("out of memory"),
            }
        );
        if gpu != Some(true) {
            let attempt = start(&mut db, false)?.attempt;
            events::save(&mut db, attempt, &end)?;
        }
        assert_eq!(db.query_row("SELECT state FROM job WHERE id='J2.3'", [], |r| r.get::<_, String>(0))?, "failed");
        assert_eq!(db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, u32>(0))?, 1);
    }
    Ok(())
}

#[test]
fn only_three_different_scripts_in_a_row_pause_the_machine() -> Result<()> {
    for distinct in [true, false] {
        let mut db = database()?;
        db.execute_batch(
            "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,state,error_title,place,ended_at)
             VALUES ('J2.4',2,4,'Modes','Blade.java','eigen',0,'{}','s5','f5','failed','test',5,100000),
                    ('J2.5',2,5,'Clip','Clip.java','load',0,'{}','s6','f6','failed','test',6,110000);
             INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at,ended_at)
             VALUES ('J2.4',1,'win','test',2,8000,'test',0,99000,100000),
                    ('J2.5',1,'win','test',2,8000,'test',0,100000,110000)")?;
        if distinct {
            db.execute("UPDATE job SET script='Other.java' WHERE id='J2.3'", [])?;
        }
        let attempt = start(&mut db, false)?.attempt;
        let end = Update::End(End { error: Some("Solver stopped.".into()), ..End::default() });
        events::save(&mut db, attempt, &end)?;
        let paused = db.query_row("SELECT paused_by FROM machine", [], |r| r.get::<_, Option<String>>(0))?;
        assert_eq!(paused.as_deref(), distinct.then_some("engine"));
    }
    Ok(())
}

#[test]
fn accounting_and_pressure_use_only_this_workers_observations() -> Result<()> {
    use crate::settings;
    use comsolq_engine::memory::Pressure;
    let mut db = database()?;
    let run = start(&mut db, false)?;
    let attempt = run.attempt;
    let (a, rx) = active(run);
    let computer = settings::Computer::read()?;
    let mut state =
        State { jobs: crate::queue::read(&db)?.jobs, machines: settings::read(&db, &computer)?, ..State::default() };
    let mut workers = Workers::default();
    workers.active.insert(attempt, a);
    let mut inputs = Inputs::default();
    inputs.jobs.insert("J2.3".into(), Default::default());
    let sample = Sample { memory_mb: 2048, cores: 1.5, reserved_mb: Some(3072), ..Default::default() };
    workers.update(&mut db, &Notice::local(attempt, Update::Event(Event::Usage(sample))))?;
    workers.account(&mut state, &mut inputs, &computer);
    let pc = &state.machines[0];
    assert_eq!((pc.ours.cores, pc.ours.memory), (1.5, 2.));
    assert_eq!(pc.others.memory, (computer.in_use().memory - 2.).max(0.));
    assert_eq!(pc.others.cores, (computer.in_use().cores - 1.5).max(0.));
    let cpu = pc.cpu_load.unwrap();
    assert_eq!(cpu.at_ms, computer.measured_at);
    assert_eq!(cpu.percent, computer.in_use().cores / f64::from(computer.cores) * 100.);
    assert_eq!(pc.gpu_load, computer.gpu_load);
    workers.budgets.get_mut("win").unwrap().commit = Some(30 * 1024);
    workers.budgets.get_mut("win").unwrap().available = 20 * 1024;
    workers.caps(&state, &[]);
    assert!(matches!(rx.try_recv(), Ok(Control::Cap(30720))));
    workers.active.get_mut(&attempt).unwrap().monitor.first_over = true;
    workers.caps(&state, &[]);
    assert!(matches!(rx.try_recv(), Ok(Control::Cap(20480))));
    inputs.probes = 1;
    inputs.mesh_usage = Sample { memory_mb: 1024, cores: 0.5, reserved_mb: Some(1536), ..Default::default() };
    workers.account(&mut state, &mut inputs, &computer);
    assert_eq!((state.machines[0].ours.cores, state.machines[0].ours.memory), (2., 3.));
    workers.budgets.get_mut("win").unwrap().commit = Some(30 * 1024);
    workers.budgets.get_mut("win").unwrap().available = 20 * 1024;
    workers.caps(&state, &[]);
    assert!(matches!(rx.try_recv(), Ok(Control::Cap(16384))));
    workers.budgets.get_mut("win").unwrap().pressure = Some(Pressure::Freeze);
    for _ in 0..2 {
        workers.protect(&mut db, &state, &inputs)?;
    }
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(true))));
    assert!(rx.try_recv().is_err());
    workers.budgets.get_mut("win").unwrap().pressure = Some(Pressure::Stop);
    for _ in 0..2 {
        workers.protect(&mut db, &state, &inputs)?;
    }
    assert!(matches!(rx.try_recv(), Ok(Control::Kill)));
    assert!(rx.try_recv().is_err());
    Ok(())
}
