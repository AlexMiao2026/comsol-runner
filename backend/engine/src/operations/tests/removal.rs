#[test]
fn a_launch_between_preview_and_removal_protects_the_whole_selection() {
    let mut db = setup();
    db.execute("UPDATE job SET state='waiting' WHERE id='J2.2'", []).unwrap();
    let mut request = Request {
        context: Context { dry_run: true, ..context() },
        action: Action::Stop {
            jobs: vec!["J2.3".into(), "J2.2".into()],
            mine: false,
            waiting_only: true,
            keep: true,
            note: None,
        },
    };
    let preview = edit::change(&mut db, BY, &request, &State::default(), &Default::default()).unwrap();
    assert_eq!(preview.data["jobs"], json!(["J2.3", "J2.2"]));
    request.context.dry_run = false;
    db.execute("UPDATE job SET state='running' WHERE id='J2.2'", []).unwrap();
    let error = edit::change(&mut db, BY, &request, &State::default(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("J2.2 is no longer waiting"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='running'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM message"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    let Action::Stop { jobs, .. } = &mut request.action else { panic!() };
    jobs.pop();
    let report = ask(&mut db, request.action);
    assert_eq!(report.data["jobs"], json!(["J2.3"]));
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
}

#[test]
fn stop_signals_running_and_only_restores_waiting() {
    let mut db = setup();
    let report = ask(&mut db, stop("J2"));
    assert_eq!(number(&db, "SELECT force_stop FROM job_input WHERE job_id='J2.2'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='stopping'"), 1);
    assert_eq!(waiting(&mut db, &["J2.3"]).code, 3);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='stopping'"), 1);
}

#[test]
fn a_removal_and_its_message_are_undone_together() {
    let mut db = setup();
    finish(&mut db, "J2.2", None);
    let report = ask(&mut db, stop("J2.3"));
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended'"), 1);
    assert!(waiting(&mut db, &["J2"]).message.contains("Check the gap"));
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE withdrawn_at IS NULL"), 0);
    assert_eq!(waiting(&mut db, &["J2"]).data["pending"], true);
    finish(&mut db, "J2.3", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 0);
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE withdrawn_at IS NULL"), 1);
}

#[test]
fn stop_mine_gives_one_message_for_many_removals_and_keeps_the_other_project() {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5),
                ('J1.1',1,1,'Clip','Clip.java','load',1,'{}','s6','f6',6);",
    )
    .unwrap();
    finish(&mut db, "J2.2", None);
    let report = ask(&mut db, Action::Stop { jobs: vec![], mine: true, waiting_only: false, keep: true, note: None });
    assert_eq!(report.data["jobs"], json!(["J2.3", "J2.4"]));
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 3);
}
