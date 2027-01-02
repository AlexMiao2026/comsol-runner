#[test]
fn experiment_inspection_keeps_attempt_codes_and_excludes_unrelated_batch_members() -> Result<()> {
    let mut db = setup();
    let register = Action::RegisterProject { code: "sc".into(), name: "snap-clip".into() };
    let request = Request { action: register.clone(), context: Context { dry_run: true, ..context() } };
    act(&mut db, BY, &request, &State::default(), &Default::default(), &mut Delivery::default(), &Default::default())?;
    assert_eq!(number(&db, "SELECT count(*) FROM project_registry"), 0);
    assert_eq!(ask(&mut db, register).data["code"], "SC");
    for (job, task) in [("J2.1", 10), ("J2.2", 2), ("J2.3", 3)] {
        let spec = comsolq_shared::experiment::ExperimentSpec::parse(&format!("SC8.{task}.1"))?;
        let experiment = crate::experiments::resolve(&db, &spec, job)?;
        db.execute("UPDATE job SET experiment_id=? WHERE id=?", params![experiment, job])?;
    }
    ask(&mut db, Action::MachineCode { id: "win".into(), code: "w2".into() });
    let show = |name: &str| Action::Show { jobs: vec![name.into()], lines: None, follow: false };
    let report = ask(&mut db, show("sc8"));
    let jobs = report.data["jobs"].as_array().unwrap();
    assert_eq!(jobs.iter().map(|j| j["id"].as_str().unwrap()).collect::<Vec<_>>(), ["J2.2", "J2.3", "J2.1"]);
    assert_eq!(jobs[0]["displayId"], "SC8.2.1-W");
    assert_eq!(jobs[0]["attempt"], 1);
    assert_eq!(jobs[1]["displayId"], "SC8.3.1");
    assert!(jobs[1]["machineCode"].is_null());
    assert!(report.message.contains("SC8.2.1-W (J2.2)"));
    let single = ask(&mut db, show("SC8.10.1-w"));
    assert_eq!(single.data["jobs"][0]["id"], "J2.1");
    assert!(select_current(&db, &["SC8.10.1-W".into()], &context()).is_err());
    let history = ask(
        &mut db,
        Action::History {
            before: None,
            last_seconds: None,
            project: None,
            state: None,
            search: Some("experiment:SC8".into()),
        },
    );
    assert_eq!(history.data["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(history.data["jobs"][0]["displayId"], "SC8.10.1-W");
    let queue = crate::queue::read(&db)?;
    assert_eq!(queue.jobs[1].experiment.as_ref().unwrap().display_id, "SC8.10.1-W");
    let page = crate::queue::timeline::page(&db, 0)?;
    assert_eq!(page.runs[0].experiment.as_ref().unwrap().display_id, "SC8.10.1-W");
    assert!(page.runs[1].experiment.is_none());
    Ok(())
}

#[test]
fn experiment_retarget_and_undo_reserve_the_new_scope_atomically() -> Result<()> {
    let mut db = setup();
    let spec = comsolq_shared::experiment::ExperimentSpec {
        name: "snap-clip".into(),
        ..comsolq_shared::experiment::ExperimentSpec::parse("SC1.1.1")?
    };
    let id = crate::experiments::resolve(&db, &spec, "inputs")?;
    db.execute("UPDATE job SET experiment_id=? WHERE id='J2.3'", [id])?;
    let edit = Action::Set {
        jobs: vec!["J2.3".into()],
        change: Changes { machine: Some(Choice::Fixed("win".into())), ..Changes::default() },
    };
    let changed = ask(&mut db, edit.clone());
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE dedup_scope=experiment_id||':win'"), 1);
    back(&mut db, &changed)?;
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE dedup_scope=experiment_id||':'"), 1);
    db.execute("UPDATE job SET experiment_id=?,asked_machine='win' WHERE id='J2.1'", [id])?;
    let request = Request { context: context(), action: edit };
    let error = act(
        &mut db,
        BY,
        &request,
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
        &Default::default(),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("repeat existing work"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE id='J2.3' AND asked_machine IS NULL"), 1);
    db.execute_batch("UPDATE job SET latest=0 WHERE id='J2.1'; UPDATE job SET again_of='J2.1' WHERE id='J2.3';")?;
    assert_eq!(selection::inspect(&db, &["J2.1".into()])?, ["J2.1"]);
    assert_eq!(selection::inspect(&db, &["SC1.1.1".into()])?.len(), 2);
    Ok(())
}

#[test]
fn selection_and_history_match_exact_roots_and_run_numbers() {
    let mut db = setup();
    for id in ["J1", "J2.4", "J02", "J2.0", "invalid"] {
        assert!(select(&db, &[id.into()], &context(), true).is_err());
    }
    let ids = select(&db, &["J2.3".into(), "J2".into()], &context(), true).unwrap();
    assert_eq!(ids, ["J2.3", "J2.1", "J2.2"]);
    assert_eq!(select(&db, &["J1".into()], &Context { any: true, ..context() }, true).unwrap(), ["J1"]);
    assert_eq!(ask(&mut db, Action::Mine).data["ids"], json!(["J2"]));
    for (project, total) in [(context().project, 3), ("snap-clip".into(), 4)] {
        let history = ask(
            &mut db,
            Action::History {
                before: None,
                last_seconds: None,
                project: Some(project),
                state: Some("done".into()),
                search: Some("JAVA".into()),
            },
        );
        assert_eq!(history.data["jobs"].as_array().unwrap().len(), total);
    }
    assert!(
        ask(&mut db, Action::History { before: None, last_seconds: Some(1), project: None, state: None, search: None })
            .message
            .contains("No ended")
    );
}

#[test]
fn history_keeps_live_siblings_and_only_includes_an_old_run_by_its_number() {
    let mut db = setup();
    finish(&mut db, "J2.2", Some("No selection"));
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,latest,state,ended_at)
         VALUES ('J2.4',2,4,'Clip','Old.java','load',1,'{}','s5','f5',5,0,'stopped',99000);",
    ).unwrap();
    let mut history = |search: &str| {
        let report = ask(
            &mut db,
            Action::History {
                before: None,
                last_seconds: Some(60),
                project: None,
                state: Some("failed".into()),
                search: Some(search.into()),
            },
        );
        report.data["jobs"].as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(history("J2.3"), ["J2.1", "J2.2", "J2.3"]);
    assert!(history("Old.java").is_empty());
    assert_eq!(history("j2.4"), ["J2.1", "J2.2", "J2.3", "J2.4"]);
}

#[test]
fn undo_checks_every_job_in_a_mixed_change_before_restoring_any_of_them() {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
         VALUES ('J1.1',1,1,'Clip','Clip.java','load',1,'{}','s5','f5',5);",
    )
    .unwrap();
    let request = Request {
        context: Context { any: true, ..context() },
        action: Action::Pause { jobs: vec!["J2.3".into(), "J1.1".into()], paused: true },
    };
    let report = act(
        &mut db,
        BY,
        &request,
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
        &Default::default(),
    )
    .unwrap();
    assert!(matches!(back(&mut db, &report).unwrap(), comsolq_shared::Answer::Refused { .. }));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 2);
    let answer =
        history::undo(&mut db, BY, report.undo.unwrap(), &request.context, |tx, _, before| undo(tx, before)).unwrap();
    assert!(matches!(answer, comsolq_shared::Answer::Done { .. }));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 0);
}

#[test]
fn choices_preview_and_undo() {
    let mut db = setup();
    let mut settings = Changes {
        machine: Some(Choice::Fixed("wIn".into())),
        cores: Some(Choice::Fixed(8)),
        memory: Some(Choice::Fixed(16)),
        gpu: Some(Choice::Fixed(Gpu::On)),
        priority: Some(Priority::High),
        ..Changes::default()
    };
    let action = Action::Set { jobs: vec!["J2".into()], change: settings.clone() };
    let preview = act(
        &mut db,
        BY,
        &Request { context: Context { dry_run: true, ..context() }, action: action.clone() },
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
        &Default::default(),
    )
    .unwrap();
    assert!(preview.undo.is_none());
    assert_eq!(preview.data["plan"][0]["set"]["cores"], 8);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    let changed = ask(&mut db, action);
    assert_eq!(changed.data["jobs"], json!(["J2.3"]));
    assert_eq!(number(&db, "SELECT count(*) FROM event_job"), 1);
    assert_eq!(number(&db, "SELECT asked_memory_mb FROM job WHERE id='J2.3'"), 16384);
    back(&mut db, &changed).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    assert!(choices(&db, &settings, &Fixed::default(), false).is_err());
    settings.cores = Some(Choice::Fixed(25));
    assert!(choices(&db, &settings, &Fixed::default(), true).is_err());
    settings.cores = Some(Choice::Auto);
    settings.memory = Some(Choice::Fixed(53));
    assert!(choices(&db, &settings, &Fixed::default(), true).is_err());
}
