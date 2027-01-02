#[test]
fn pending_helper_receipt_does_not_hide_the_final_log() -> Result<()> {
    let mut db = setup();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let scratch = root.join("attempt-1");
    let logs = root.join("logs").join("J2.2");
    std::fs::create_dir(&scratch)?;
    std::fs::create_dir_all(&logs)?;
    std::fs::write(scratch.join("script.log"), "running\n")?;
    std::fs::write(logs.join("script.log"), "ALL DONE\n")?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [root.to_str()])?;
    db.execute("INSERT INTO run_control(attempt_id,group_name,folder) VALUES(3,'worker',?)", [scratch.to_str()])?;
    let show = Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false };
    assert_eq!(ask(&mut db, show.clone()).data["jobs"][0]["log"], json!(["script.log", "running"]));
    db.execute("UPDATE attempt SET ended_at=? WHERE id=3", [now()])?;
    finish(&mut db, "J2.2", None);
    assert_eq!(number(&db, "SELECT count(*) FROM run_control WHERE attempt_id=3"), 1);
    assert_eq!(ask(&mut db, show).data["jobs"][0]["log"], json!(["script.log", "ALL DONE"]));
    Ok(())
}

#[test]
fn show_tails_the_real_log_files_and_follow_reports_tens() {
    let mut db = setup();
    let folder = tempfile::tempdir().unwrap();
    let logs = folder.path().join("logs/J2.2");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("script.log"), "start\nstep 4\n").unwrap();
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.path().canonicalize().unwrap().to_str()]).unwrap();
    let shown = ask(&mut db, Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false });
    assert!(shown.message.contains("step 4 of 10"));
    assert_eq!(shown.data["jobs"][0]["log"], json!(["script.log", "step 4"]));
    let follow = ask(&mut db, Action::Show { jobs: vec!["J2".into()], lines: None, follow: true });
    assert_eq!(follow.code, 4);
    assert!(follow.message.contains("40%"));
    std::fs::hard_link(logs.join("script.log"), folder.path().join("outside.log")).unwrap();
    let action = Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false };
    let result = act(
        &mut db,
        BY,
        &Request { context: context(), action },
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
        &Default::default(),
    );
    assert!(result.unwrap_err().to_string().contains("without links"));
}

#[test]
fn follow_shows_the_live_upload_separately_from_solver_progress() -> Result<()> {
    let db = setup();
    db.execute("UPDATE attempt SET percent=0,stage='start' WHERE job_id='J2.2'", [])?;
    let mut state = State { jobs: crate::queue::read(&db)?.jobs, ..Default::default() };
    state.jobs.iter_mut().find(|j| j.id == "J2.2").unwrap().stage = "Uploading 62%".into();
    let shown = reports::show(&db, &["J2.2".into()], None, true, &state, &Default::default())?;
    assert!(shown.message.ends_with("Uploading 62%"), "{}", shown.message);
    let job = &shown.data["jobs"][0];
    assert_eq!(job["stage"], "start");
    assert_eq!(job["stageLabel"], "Uploading 62%");
    assert_eq!(job["percent"], 0);
    Ok(())
}

#[test]
fn show_includes_live_commit_pressure_alongside_saved_warnings() -> Result<()> {
    let db = setup();
    let mut state = State { jobs: crate::queue::read(&db)?.jobs, ..Default::default() };
    let job = state.jobs.iter_mut().find(|j| j.id == "J2.2").unwrap();
    job.warning = "Windows Commit is near the job limit.".into();
    let shown = reports::show(&db, &["J2.2".into()], None, false, &state, &Default::default())?;
    assert!(shown.message.contains("Windows Commit"));
    assert_eq!(
        shown.data["jobs"][0]["warnings"],
        json!(["Windows Commit is near the job limit.", "Takes longer than usual. Wait."])
    );
    Ok(())
}

#[test]
fn show_reports_the_live_reasons_for_each_placement() -> Result<()> {
    use comsolq_shared::queue::{Hold, HoldReason};
    let db = setup();
    let mut state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let job = state.jobs.iter_mut().find(|j| j.id == "J2.3").unwrap();
    job.why = "Waiting for cores on win.".into();
    job.holds = vec![Hold {
        machine: "win".into(),
        gpu: false,
        reason: HoldReason::Cores { required: 8, available: 4 },
        blocking_job: None,
    }];
    let report = reports::show(&db, &["J2.3".into()], None, false, &state, &Default::default())?;
    assert!(report.message.contains("Waiting for cores on win."));
    assert!(report.message.contains("win · CPU needs 8 cores. 4 available."));
    assert_eq!(
        report.data["jobs"][0]["holds"],
        json!([
            {"machine":"win","gpu":false,"reason":"cores","required":8,"available":4}
        ])
    );
    Ok(())
}
