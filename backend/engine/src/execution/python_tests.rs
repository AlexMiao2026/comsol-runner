use super::*;

fn python_job() -> Result<Connection> {
    let db = completed_siblings()?;
    db.execute_batch(
        r#"UPDATE machine SET comsol_path='';
           UPDATE job SET script='sample.py',kind='sweep',gpu_able=0,params='{"seed_id":"007"}',
             python='{"environment":"science","requires":["numpy"],"inputs":["data.csv"],"outputs":["force.csv"]}'
           WHERE id='J2.3';
           UPDATE job_input SET class='sample.py' WHERE job_id='J2.3';
           INSERT INTO file(submission_id,category,path,source,state,bytes,sha256) VALUES
             (2,'original','sample.py','sample.py','ready',42,lower(hex(zeroblob(32)))),
             (2,'original','data.csv','data.csv','ready',7,lower(hex(zeroblob(32)))),
             (2,'original','extra.py','extra.py','ready',1,lower(hex(zeroblob(32))))"#,
    )?;
    Ok(db)
}

#[test]
fn a_python_failure_retries_once_by_default_and_can_succeed() -> Result<()> {
    let mut db = python_job()?;
    let first = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let failed = Update::End(End { error: Some("Python exited with code 1.".into()), ..End::default() });
    events::save(&mut db, first.attempt, &failed)?;
    let second = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    assert_eq!(second.spec.number, 2);
    events::save(&mut db, second.attempt, &Update::End(End::default()))?;
    let job = crate::queue::read(&db)?.jobs.into_iter().find(|j| j.id == "J2.3").unwrap();
    assert_eq!((job.retries_used, job.retries), (1, 1));
    assert_eq!(job.state, comsolq_shared::queue::JobState::Done);
    assert!(job.error.trim().is_empty());
    Ok(())
}

#[test]
fn python_recovery_keeps_the_same_inputs_process_and_stop_request() -> Result<()> {
    let mut db = python_job()?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let spec = &run.spec;
    assert!(spec.comsol.as_os_str().is_empty());
    assert_eq!(spec.script, spec.class);
    assert_eq!(spec.params[0], ("seed_id".into(), "007".into()));
    let python = spec.python.as_ref().unwrap();
    assert_eq!(python.environment, "science");
    assert_eq!(python.requires, ["numpy"]);
    assert_eq!(python.inputs, ["data.csv"]);
    assert_eq!(spec.python_originals.len(), 2);
    assert_eq!(spec.python_originals[0].path, "original/data.csv");
    assert_eq!(spec.python_originals[1].path, "original/sample.py");
    assert_eq!(spec.python_originals[1].bytes, 42);
    assert_eq!(spec.python_originals[1].sha256, "0".repeat(64));
    assert_eq!(python.outputs, spec.patterns);
    assert!(!spec.keep_model && !spec.java_io && !spec.gpu);
    assert_eq!(run.monitor.budget_mb, u64::from(start().memory) * 1024);
    let attempt = run.attempt;
    events::save(&mut db, attempt, &Update::Event(Event::Started { pid: 125, created: 987654 }))?;
    db.execute_batch("UPDATE job SET state='stopping' WHERE id='J2.3'")?;
    let mut resumed = launch::recover(&db)?.pop().unwrap();
    assert_eq!(resumed.spec.group, spec.group);
    assert_eq!(resumed.spec.python, spec.python);
    assert_eq!(resumed.spec.python_originals, spec.python_originals);
    assert_eq!(resumed.spec.resume, Some((125, 987654)));
    assert_eq!(resumed.stop, Some(false));
    resumed.monitor.usage(&mut db, attempt, &worker::Sample::default(), None, Instant::now())?;
    assert_eq!(launch::recover(&db)?.len(), 1);
    events::save(&mut db, attempt, &Update::End(End { stopped: true, ..End::default() }))?;
    assert!(launch::recover(&db)?.is_empty());
    assert_eq!(db.query_row("SELECT state FROM job WHERE id='J2.3'", [], |r| r.get::<_, String>(0))?, "stopped");
    Ok(())
}

#[test]
fn python_progress_records_peaks_without_solver_metrics_and_writes_the_manifest() -> Result<()> {
    let mut db = python_job()?;
    let root = tempfile::tempdir()?;
    let folder = root.path().canonicalize()?.join("J2");
    fs::create_dir(&folder)?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
    manifest::register(&db)?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    let mut p = Progress::default();
    p.started = true;
    p.cpu_seconds = Some(0.0625);
    p.peak_memory_mb = 33;
    p.peak_reserved_mb = 51;
    let update = Update::Event(Event::Progress { progress: Box::new(p), percent: Some(100) });
    events::save(&mut db, run.attempt, &update)?;
    let observed: bool = db.query_row(
        "SELECT stage='run' AND percent=99 AND peak_memory_mb=33 AND peak_reserved_mb=51 AND cpu_seconds=0.0625
                AND used_cudss IS NULL AND first_solve_mb IS NULL AND steps_total IS NULL
         FROM attempt WHERE id=?",
        [run.attempt],
        |r| r.get(0),
    )?;
    assert!(observed);
    events::save(&mut db, run.attempt, &Update::End(End { exit: Some(0), ..End::default() }))?;
    manifest::next(&db)?.unwrap().save().acknowledge(&db)?;
    let json: Value = serde_json::from_slice(&fs::read(folder.join("job.json"))?)?;
    let job = &json["jobs"][2];
    assert_eq!(job["state"], "done");
    assert_eq!(job["python"], serde_json::to_value(&run.spec.python)?);
    assert_eq!(job["attempts"][0]["cores"], 2);
    assert_eq!(job["attempts"][0]["peakMemoryMB"], 33);
    assert_eq!(job["attempts"][0]["cpuSeconds"], 0.0625);
    Ok(())
}

#[test]
fn windows_allocation_failure_between_samples_warns_and_retries_commit_once() -> Result<()> {
    let mut db = python_job()?;
    let end = Update::End(End {
        exit: Some(1),
        error: Some("Python ran out of memory. See script.log.".into()),
        ..End::default()
    });
    for index in 0..2 {
        let request = Start { memory: 4, ..start() };
        let mut run = launch::reserve(&mut db, &request, "Free.", None, None, None)?.unwrap();
        let sample =
            worker::Sample { memory_mb: 303, reserved_mb: Some(331), cap_mb: Some(5758), ..Default::default() };
        run.monitor.usage(&mut db, run.attempt, &sample, None, Instant::now())?;
        let mut p = Progress::default();
        p.peak_memory_mb = 1243;
        p.peak_reserved_mb = 4773;
        events::save(&mut db, run.attempt, &Update::Event(Event::Progress { progress: Box::new(p), percent: None }))?;
        events::save(&mut db, run.attempt, &end)?;
        if index == 0 {
            let retry: u32 = db.query_row(
                "SELECT commit_retry_mb FROM attempt WHERE id=? AND requeued_why='out of memory'
                 AND refused_mb IS NULL AND memory_mb=4096",
                [run.attempt],
                |r| r.get(0),
            )?;
            assert_eq!(retry, 6205);
            let alert: String = db.query_row("SELECT text FROM message WHERE kind='warning'", [], |r| r.get(0))?;
            assert!(alert.contains("4773 MiB") && alert.contains("one retry"), "{alert}");
        }
    }
    let text: String = db.query_row("SELECT text FROM message WHERE kind='ended'", [], |r| r.get(0))?;
    assert!(text.contains("4773 MiB") && text.contains("5758 MiB") && text.contains("script.log"), "{text}");
    assert!(!text.contains("reached") && !text.contains("mesh"));
    Ok(())
}

#[test]
fn python_allocation_failure_retries_once_without_mesh_advice() -> Result<()> {
    let mut db = python_job()?;
    let error = "Python ran out of memory. See script.log.";
    let end = Update::End(End { error: Some(error.into()), ..End::default() });
    for memory in [8, 12] {
        let request = Start { memory, ..start() };
        let run = launch::reserve(&mut db, &request, "Free.", None, None, None)?.unwrap();
        events::save(&mut db, run.attempt, &end)?;
    }
    let title: String =
        db.query_row("SELECT error_title FROM job WHERE id='J2.3' AND state='failed'", [], |r| r.get(0))?;
    assert_eq!(title, error);
    let message: String = db.query_row("SELECT text FROM message WHERE kind='ended'", [], |r| r.get(0))?;
    assert!(!message.contains("mesh"));
    Ok(())
}
