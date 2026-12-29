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
    let report = act(&mut db, BY, &request, &State::default(), &Default::default(), &mut Delivery::default()).unwrap();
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
