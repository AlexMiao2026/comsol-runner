fn with_replacement() -> Connection {
    let db = setup();
    db.execute_batch(
        "UPDATE job SET latest=0,state='stopped',ended_at=95010 WHERE id='J2.3';
        INSERT INTO submission(id,name,project,agent,session,machine_id,folder,submitted_at)
          VALUES (3,'Clip','snap-clip','Codex','claude:test','win','J3',96000);
        INSERT INTO submission_source VALUES(3,'/work/snap-clip');
        INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,again_of)
          VALUES ('J3',3,0,'Clip','Clip.java','load',1,'{}','s4','f4',5,'J2.3');",
    )
    .unwrap();
    db
}

#[test]
fn stale_stop_kill_and_remove_leave_the_replacement_and_other_runs_untouched() {
    let mut db = with_replacement();
    for label in ["J2.3", "J2"] {
        for (keep, waiting_only) in [(true, false), (false, false), (true, true)] {
            let action = Action::Stop { jobs: vec![label.into()], mine: false, waiting_only, keep, note: None };
            let request = Request { context: context(), action };
            let error = act(
                &mut db,
                BY,
                &request,
                &State::default(),
                &Default::default(),
                &mut Delivery::default(),
                &Default::default(),
            )
            .unwrap_err();
            assert!(error.to_string().contains("J2.3 was replaced by J3"));
        }
    }
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE id='J3' AND state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE id='J2.2' AND state='running'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
}

#[test]
fn a_replacement_is_part_of_the_original_batch() {
    let mut db = with_replacement();
    assert_eq!(select(&db, &["J2".into(), "J3".into()], &context(), true).unwrap(), ["J2.1", "J2.2", "J3"]);
    for label in ["J2", "J2.3"] {
        let error = select_current(&db, &[label.into()], &context()).unwrap_err();
        assert!(error.to_string().contains("J2.3 was replaced by J3"));
    }
    assert_eq!(select_current(&db, &["J3".into()], &context()).unwrap(), ["J3"]);
    finish(&mut db, "J2.2", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 4);
    finish(&mut db, "J3", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 0);
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended' AND submission_id=2"), 1);
}

fn guarded_set(db: &Connection, ids: &[&str], change: Changes) -> Action {
    let state = State { jobs: crate::queue::read(db).unwrap().jobs, ..State::default() };
    let jobs: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
    let shown = reports::show(db, &jobs, None, false, &state, &Default::default()).unwrap();
    let expected = shown.data["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| serde_json::from_value(job["editState"].clone()).unwrap())
        .collect();
    Action::GuardedSet { expected, change }
}

fn refused_edit(db: &mut Connection, action: Action) -> String {
    let request = Request { context: context(), action };
    edit::change(db, BY, &request, &State::default(), &Default::default()).unwrap_err().to_string()
}

#[test]
fn defaults_apply_to_future_jobs_and_retry_edits_are_guarded_and_undoable() -> Result<()> {
    let mut db = setup();
    assert_eq!(ask(&mut db, Action::Retries { default: None }).data["retries"], 1);
    retry_default(&mut db, BY, true, Some(3))?;
    assert_eq!(default_retries(&db)?, 1);
    ask(&mut db, Action::Retries { default: Some(2) });
    assert_eq!(default_retries(&db)?, 2);
    let limit = || Changes { retries: Some(0), ..Changes::default() };
    let stale = guarded_set(&db, &["J2.3"], limit());
    let report = ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change: limit() });
    assert_eq!(number(&db, "SELECT retry_limit FROM job WHERE id='J2.3'"), 0);
    assert!(refused_edit(&mut db, stale).contains("allows 0 retries"));
    back(&mut db, &report)?;
    assert_eq!(number(&db, "SELECT retry_limit FROM job WHERE id='J2.3'"), 1);
    Ok(())
}

#[test]
fn guarded_set_checks_the_edited_field_in_the_transaction_and_allows_a_fresh_retry() -> Result<()> {
    let mut db = setup();
    db.execute("UPDATE job SET asked_cores=4 WHERE id='J2.3'", [])?;
    let cores = |n| Changes { cores: Some(Choice::Fixed(n)), ..Changes::default() };
    let stale = guarded_set(&db, &["J2.3"], cores(2));
    ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change: cores(8) });
    let error = refused_edit(&mut db, stale);
    assert!(error.contains("J2.3") && error.contains("8 cores"), "{error}");
    assert_eq!(number(&db, "SELECT asked_cores FROM job WHERE id='J2.3'"), 8);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 1);

    let action = guarded_set(&db, &["J2.3"], cores(2));
    db.execute("UPDATE job SET priority=1 WHERE id='J2.3'", [])?;
    let state = State { now: 100.0, jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let request = Request { context: context(), action };
    let report = edit::change(&mut db, BY, &request, &state, &Default::default())?;
    assert_eq!(number(&db, "SELECT asked_cores FROM job WHERE id='J2.3' AND priority=1"), 2);
    back(&mut db, &report)?;
    assert_eq!(number(&db, "SELECT asked_cores FROM job WHERE id='J2.3' AND priority=1"), 8);
    Ok(())
}

#[test]
fn one_stale_or_ineligible_run_refuses_the_whole_edit() -> Result<()> {
    let mut db = setup();
    db.execute("UPDATE job SET state='waiting' WHERE id='J2.2'", [])?;
    let change = Changes { priority: Some(Priority::Low), ..Changes::default() };
    let action = guarded_set(&db, &["J2.2", "J2.3"], change);
    db.execute("UPDATE job SET priority=1 WHERE id='J2.3'", [])?;
    let error = refused_edit(&mut db, action.clone());
    assert!(error.contains("J2.3") && error.contains("High"), "{error}");
    db.execute("UPDATE job SET priority=2,state='running' WHERE id='J2.3'", [])?;
    let error = refused_edit(&mut db, action);
    assert!(error.contains("J2.3") && error.contains("running"), "{error}");
    let mixed = Changes { keep_model: Some(true), cores: Some(Choice::Fixed(4)), ..Changes::default() };
    let action = guarded_set(&db, &["J2.2", "J2.3"], mixed);
    assert!(refused_edit(&mut db, action).contains("running"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE priority<>2 OR keep_model OR asked_cores IS NOT NULL"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    let keep = Changes { keep_model: Some(true), ..Changes::default() };
    let action = guarded_set(&db, &["J2.3"], keep);
    ask(&mut db, action.clone());
    assert!(refused_edit(&mut db, action).contains("Keep model on"));
    Ok(())
}

#[test]
fn guarded_set_reports_each_current_resource_choice_and_a_lost_gpu_option() -> Result<()> {
    for (change, update, current) in [
        (Changes { memory: Some(Choice::Auto), ..Changes::default() }, "asked_memory_mb=8192", "8 GB"),
        (Changes { machine: Some(Choice::Auto), ..Changes::default() }, "asked_machine='win'", "win"),
        (Changes { gpu: Some(Choice::Auto), ..Changes::default() }, "asked_gpu=0", "GPU set to off"),
        (Changes { gpu: Some(Choice::Fixed(Gpu::On)), ..Changes::default() }, "gpu_able=0", "no longer use the GPU"),
    ] {
        let mut db = setup();
        let action = guarded_set(&db, &["J2.3"], change);
        db.execute(&format!("UPDATE job SET {update} WHERE id='J2.3'"), [])?;
        let error = refused_edit(&mut db, action);
        assert!(error.contains("J2.3") && error.contains(current), "{error}");
        assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    }
    Ok(())
}

#[test]
fn guarded_set_never_redirects_a_removed_machine_to_a_similar_name() -> Result<()> {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO machine(id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES('node','Node 1','node','','jobs','Windows','CPU',8,16384,8,12288),
               ('other','Node 2','other','','jobs','Windows','CPU',8,16384,8,12288);",
    )?;
    let change = Changes { machine: Some(Choice::Fixed("node".into())), ..Changes::default() };
    let action = guarded_set(&db, &["J2.3"], change.clone());
    db.execute("UPDATE machine SET removed_at=1000 WHERE id='node'", [])?;
    let error = refused_edit(&mut db, action);
    assert!(error.contains("node") && error.contains("unavailable"), "{error}");
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_machine IS NOT NULL"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);

    ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change });
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_machine='other'"), 1);
    Ok(())
}

#[test]
fn guarded_set_detects_a_requeue_or_restart_even_when_the_state_matches() -> Result<()> {
    let mut db = setup();
    let cores = Changes { cores: Some(Choice::Fixed(4)), ..Changes::default() };
    let waiting = guarded_set(&db, &["J2.3"], cores.clone());
    let keep = Changes { keep_model: Some(true), ..Changes::default() };
    let running = guarded_set(&db, &["J2.2"], keep);
    db.execute_batch(
        "UPDATE job SET state='running' WHERE id='J2.3';
         UPDATE attempt SET ended_at=60000, requeued_why='restart' WHERE job_id='J2.2';
         INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at,ended_at,requeued_why)
         VALUES('J2.3',1,'win','free',8,4096,'test',0,60000,70000,'restart'),
               ('J2.2',2,'win','free',8,4096,'test',0,70000,NULL,NULL);
         UPDATE job SET state='waiting' WHERE id='J2.3';",
    )?;
    for action in [waiting, running] {
        assert!(refused_edit(&mut db, action).contains("another attempt"));
    }
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL OR keep_model"), 0);
    let fresh = guarded_set(&db, &["J2.3"], cores);
    ask(&mut db, fresh);
    assert_eq!(number(&db, "SELECT asked_cores FROM job WHERE id='J2.3'"), 4);
    Ok(())
}

#[test]
fn guarded_set_never_expands_a_batch_or_follows_a_replacement() {
    let change = Changes { cores: Some(Choice::Fixed(4)), ..Changes::default() };
    let action = guarded_set(&setup(), &["J2.3"], change.clone());
    let mut db = with_replacement();
    assert!(refused_edit(&mut db, action).contains("J2.3 was replaced by J3"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    let report = ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change: change.clone() });
    assert_eq!(report.data["jobs"], json!(["J3"]));

    let mut db = setup();
    let Action::GuardedSet { mut expected, .. } = guarded_set(&db, &["J2.3"], change.clone()) else { panic!() };
    expected.push(expected[0].clone());
    let duplicate = Action::GuardedSet { expected: expected.clone(), change: change.clone() };
    assert!(refused_edit(&mut db, duplicate).contains("exact run"));
    expected.truncate(1);
    expected[0].id = "J2".into();
    assert!(refused_edit(&mut db, Action::GuardedSet { expected, change }).contains("exact run"));
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
}
