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
    assert!(!a.evaluate(&mut db, attempt, &job, room(), false, true)?);
    assert!(rx.try_recv().is_err());
    let amounts = db.query_row(
        "SELECT memory_mb,request_mb,request_ram_mb,peak_gpu_memory_mb FROM attempt WHERE id=?",
        [attempt],
        |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?, r.get::<_, u32>(2)?, r.get::<_, u32>(3)?)),
    )?;
    assert_eq!(amounts, (8192, 16384, 2000, 12288));
    let resumed = launch::recover(&db)?.pop().unwrap().monitor;
    assert_eq!((resumed.request, resumed.peak_ram, resumed.peak_commit), (16384, 2000, 16384));
    assert!(resumed.sample.is_none());
    Ok(())
}

#[test]
fn oversized_notice_uses_only_the_physical_peak_and_original_limit() -> Result<()> {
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
            assert!(!text.contains("requested"));
            assert!(text.contains("at least 54 GB"));
        }
    }
    Ok(())
}

#[test]
fn refused_allocation_is_a_lower_bound_not_a_solver_request() -> Result<()> {
    let mut db = database()?;
    for number in 1..=3 {
        let attempt = start(&mut db, false)?.attempt;
        db.execute("UPDATE attempt SET commit_cap_mb=53248,peak_reserved_mb=53248 WHERE id=?", [attempt])?;
        let end = Update::End(End { error: Some("Out of memory. hostile log".into()), ..End::default() });
        events::save(&mut db, attempt, &end)?;
        if number < 3 {
            let retry: u32 = db.query_row(
                "SELECT commit_retry_mb FROM attempt WHERE id=? AND requeued_why='no room'",
                [attempt],
                |r| r.get(0),
            )?;
            assert_eq!(retry, 53248);
        }
    }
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
        let sample =
            Sample { memory_mb: 17000, reserved_mb: Some(17000), request_mb: Some(17000), ..Sample::default() };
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
        if warnings > 0 {
            assert!(updated.warning.contains("RAM 9217 MiB") && updated.warning.contains("8192 MiB"));
            active.monitor.usage(&mut db, attempt, &sample, None, Instant::now())?;
            assert!(crate::queue::read(&db)?.jobs.pop().unwrap().warning.is_empty());
            let event: String = db.query_row("SELECT text FROM event ORDER BY id DESC LIMIT 1", [], |r| r.get(0))?;
            assert!(event.contains("RAM recovered"));
        }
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
    sample.reserved_mb = Some(9500);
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
    assert_eq!(db.query_row("SELECT count(*) FROM event WHERE kind='warning'", [], |r| r.get::<_, u32>(0))?, 8);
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
    workers.caps(&state, &inputs, &[]);
    assert!(matches!(rx.try_recv(), Ok(Control::Cap(30720))));
    workers.active.get_mut(&attempt).unwrap().monitor.first_over = true;
    workers.caps(&state, &inputs, &[]);
    assert!(rx.try_recv().is_err(), "first solve does not change Commit room");
    inputs.probes = 1;
    inputs.mesh_usage = Sample { memory_mb: 1024, cores: 0.5, reserved_mb: Some(1536), ..Default::default() };
    workers.account(&mut state, &mut inputs, &computer);
    assert_eq!((state.machines[0].ours.cores, state.machines[0].ours.memory), (2., 3.));
    workers.budgets.get_mut("win").unwrap().commit = Some(30 * 1024);
    workers.budgets.get_mut("win").unwrap().available = 20 * 1024;
    workers.caps(&state, &inputs, &[]);
    assert!(matches!(rx.try_recv(), Ok(Control::Cap(26624))));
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

#[test]
fn simultaneous_commit_warnings_keep_one_worker_running_until_pause_is_confirmed() -> Result<()> {
    let mut db = example::database();
    db.execute("INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','Clip.class',0,'[]')", [])?;
    let run = start(&mut db, false)?;
    let attempt = run.attempt;
    let (a, first) = active(run);
    let (controls, second) = mpsc::channel();
    let mut monitor = Monitor::default();
    monitor.id = "J2.2".into();
    monitor.machine = "win".into();
    let mut workers = Workers::default();
    workers.active.insert(attempt, a);
    workers.active.insert(3, Active { controls, keep: false, stop: None, monitor });
    let mut inputs = Inputs::default();
    for (id, worker) in &mut workers.active {
        inputs.jobs.insert(worker.monitor.id.clone(), Default::default());
        let sample = Sample { memory_mb: 1500, reserved_mb: Some(8300), cap_mb: Some(10000), ..Default::default() };
        worker.monitor.usage(&mut db, *id, &sample, None, Instant::now())?;
    }
    let computer = crate::settings::Computer::read()?;
    let mut state = State {
        jobs: crate::queue::read(&db)?.jobs,
        machines: crate::settings::read(&db, &computer)?,
        ..Default::default()
    };
    workers.account(&mut state, &mut inputs, &computer);
    assert!(state.jobs.iter().filter(|j| j.is_active()).all(|j| j.warning.contains("Windows Commit")));
    let budget = workers.budgets.get_mut("win").unwrap();
    budget.available = 32 * 1024;
    budget.pressure = Some(comsolq_engine::memory::Pressure::Normal);
    for _ in 0..2 {
        workers.protect(&mut db, &state, &inputs)?;
    }
    let sent: Vec<_> = first.try_iter().chain(second.try_iter()).collect();
    assert!(matches!(sent.as_slice(), [Control::Freeze(true)]), "{sent:?}");
    Ok(())
}

#[test]
fn commit_warning_precedes_the_cap_and_peak_room_survives_a_dip() -> Result<()> {
    let mut db = database()?;
    let run = start(&mut db, false)?;
    let attempt = run.attempt;
    let (mut a, rx) = active(run);
    let tick = Instant::now();
    let mut sample = Sample { memory_mb: 1200, reserved_mb: Some(7999), cap_mb: Some(10000), ..Default::default() };
    a.monitor.usage(&mut db, attempt, &sample, None, tick)?;
    assert!(a.monitor.commit_warning().is_none());
    sample.reserved_mb = Some(8000);
    for _ in 0..2 {
        a.monitor.usage(&mut db, attempt, &sample, None, tick)?;
    }
    let message: String = db.query_row("SELECT text FROM message WHERE kind='warning'", [], |r| r.get(0))?;
    assert!(message.contains("8000 of 10000 MiB"), "{message}");
    let computer = crate::settings::Computer::read()?;
    let mut state = State {
        jobs: crate::queue::read(&db)?.jobs,
        machines: crate::settings::read(&db, &computer)?,
        ..Default::default()
    };
    let mut inputs = Inputs::default();
    inputs.jobs.insert("J2.3".into(), Default::default());
    let mut workers = Workers::default();
    workers.active.insert(attempt, a);
    workers.account(&mut state, &mut inputs, &computer);
    let job = state.jobs.iter().find(|j| j.id == "J2.3").unwrap();
    assert!(job.warning.contains("Windows Commit"));
    let a = workers.active.get_mut(&attempt).unwrap();
    // A lone worker gets a warning too. Another worker allows a pause even during the first solve.
    a.evaluate(&mut db, attempt, job, room(), false, true)?;
    assert!(rx.try_recv().is_err());
    a.evaluate(&mut db, attempt, job, room(), true, true)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(true))));
    sample.frozen = true;
    sample.cap_mb = Some(11000);
    assert!(matches!(a.monitor.usage(&mut db, attempt, &sample, None, tick)?, Change::Stage));
    state.jobs = crate::queue::read(&db)?.jobs;
    workers.account(&mut state, &mut inputs, &computer);
    let job = state.jobs.iter().find(|j| j.id == "J2.3").unwrap();
    assert!(job.paused && job.warning.is_empty());
    let a = workers.active.get_mut(&attempt).unwrap();
    a.evaluate(&mut db, attempt, job, room(), true, true)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(false))));
    sample.frozen = false;
    sample.reserved_mb = Some(150);
    a.monitor.usage(&mut db, attempt, &sample, None, tick)?;
    workers.account(&mut state, &mut inputs, &computer);
    assert_eq!(inputs.jobs["J2.3"].estimate("win", false).commit_mb(8, None), 10400);
    assert_eq!(inputs.jobs["J2.3"].estimate("other", false).commit_mb(8, None), 8192);
    assert_eq!(db.query_row("SELECT count(*) FROM message WHERE kind='warning'", [], |r| r.get::<_, u32>(0))?, 1);
    Ok(())
}

#[test]
fn python_working_sets_replay_independently_of_private_commit() -> Result<()> {
    // Anonymous five-second trace (working set, Commit, job cap), all in MiB.
    let samples = [
        (4, 1, 16212),
        (363, 468, 8202),
        (1153, 6648, 10423),
        (1403, 6648, 10417),
        (1533, 6648, 13741),
        (1632, 6648, 10010),
        (1726, 6648, 10058),
        (915, 6659, 9897),
        (1348, 6659, 10079),
        (1511, 6659, 10127),
        (1624, 6659, 10479),
        (1724, 6659, 11608),
        (689, 4718, 14804),
        (1061, 4718, 15047),
        (571, 6660, 15021),
        (1272, 6660, 15117),
        (1453, 6660, 14834),
        (1567, 6660, 15140),
        (1662, 6660, 18073),
        (740, 803, 15106),
        (1203, 6663, 14993),
        (1429, 6663, 15055),
        (1550, 6663, 15013),
        (1649, 6663, 15051),
        (99, 154, 15069),
        (1082, 6664, 15143),
        (1358, 6664, 15467),
        (1484, 6664, 15080),
        (1573, 6664, 15323),
        (1665, 6664, 15167),
        (762, 6663, 15325),
        (1262, 6663, 14948),
        (1430, 6663, 15202),
        (1549, 6663, 15131),
        (1645, 6663, 15153),
    ];
    let mut db = database()?;
    db.execute("UPDATE job SET asked_memory_mb=4096 WHERE id='J2.3'", [])?;
    let request = Start {
        id: "J2.3".into(),
        machine: "win".into(),
        cores: 1,
        memory: 4,
        gpu: false,
        end: 180.,
        memory_from: "as requested".into(),
    };
    let run = launch::reserve(&mut db, &request, "Free.", None, None, None)?.unwrap();
    let attempt = run.attempt;
    let (mut a, rx) = active(run);
    a.monitor.python = true;
    let job = crate::queue::read(&db)?.jobs.pop().unwrap();
    let tick = Instant::now();
    for (index, (memory_mb, commit, cap)) in samples.into_iter().enumerate() {
        let sample =
            Sample { cores: 1., memory_mb, reserved_mb: Some(commit), cap_mb: Some(cap), ..Default::default() };
        a.monitor.usage(&mut db, attempt, &sample, None, tick + Duration::from_secs(index as u64 * 5))?;
        assert!(!a.evaluate(&mut db, attempt, &job, room(), true, true)?);
    }
    assert!(rx.try_recv().is_err());
    let mut p = Progress::default();
    p.peak_memory_mb = 1739;
    p.peak_reserved_mb = 6675;
    p.cpu_seconds = Some(173.53125);
    events::save(&mut db, attempt, &Update::Event(Event::Progress { progress: Box::new(p), percent: None }))?;
    let totals: (u32, u32, u32, u32) = db.query_row(
        "SELECT initial_memory_mb,memory_mb,peak_memory_mb,peak_reserved_mb FROM attempt WHERE id=?",
        [attempt],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    assert_eq!(totals, (4096, 4096, 1739, 6675));
    assert_eq!(db.query_row("SELECT count(*) FROM warning WHERE attempt_id=?", [attempt], |r| r.get::<_, u32>(0))?, 0);
    // A tighter cap can pause the same allocation, never promote it to a RAM booking.
    let near = Sample { memory_mb: 1739, reserved_mb: Some(6675), cap_mb: Some(7200), ..Default::default() };
    a.monitor.usage(&mut db, attempt, &near, None, tick + Duration::from_secs(180))?;
    assert!(!a.evaluate(&mut db, attempt, &job, room(), true, true)?);
    assert!(matches!(rx.try_recv(), Ok(Control::Freeze(true))));
    assert_eq!(crate::queue::read(&db)?.jobs.pop().unwrap().memory, Some(4));
    Ok(())
}

#[test]
fn missing_sample_neither_reports_zero_nor_clears_an_active_warning() -> Result<()> {
    let mut db = database()?;
    let run = start(&mut db, false)?;
    let attempt = run.attempt;
    let (mut a, _) = active(run);
    a.monitor.first_over = true;
    let high = Sample { memory_mb: 10300, reserved_mb: Some(7200), ..Default::default() };
    a.monitor.usage(&mut db, attempt, &high, None, Instant::now())?;
    let job = crate::queue::read(&db)?.jobs.pop().unwrap();
    assert!(a.evaluate(&mut db, attempt, &job, room(), false, true)?);
    let missing = Sample { unavailable: true, warning: Some("No counters".into()), ..Default::default() };
    a.monitor.usage(&mut db, attempt, &missing, None, Instant::now())?;
    assert!(a.monitor.sample.is_none());
    assert_eq!((a.monitor.peak_ram, a.monitor.peak_commit), (10300, 7200));
    assert!(crate::queue::read(&db)?.jobs.pop().unwrap().warning.contains("RAM"));
    Ok(())
}
