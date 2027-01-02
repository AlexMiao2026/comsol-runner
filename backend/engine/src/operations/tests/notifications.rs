#[test]
fn progress_warning_and_end_are_read_once_and_named_end_repeats() {
    let mut db = setup();
    db.execute_batch("UPDATE submission SET tell='each'; UPDATE warning SET code='quiet';").unwrap();
    assert_eq!(waiting(&mut db, &["J2.2"]).code, 6);
    assert_eq!(waiting(&mut db, &["J2"]).data["pending"], true);
    finish(&mut db, "J2.2", Some("Solver failed\nline two"));
    let first = waiting(&mut db, &[]);
    assert_eq!(first.code, 4);
    assert_eq!(first.data["pending"], false);
    assert_eq!(waiting(&mut db, &[]).data["pending"], true);
    finish(&mut db, "J2.3", None);
    assert_eq!(ask(&mut db, Action::Wait { jobs: vec![], wake: true }).code, 2);
    assert_eq!(ask(&mut db, Action::Wait { jobs: vec![], wake: true }).code, 0);
    assert_eq!(waiting(&mut db, &[]).code, 1);
    assert_eq!(waiting(&mut db, &["J2"]).code, 1);
    assert!(ask(&mut db, Action::Inbox { all: false }).data["messages"].as_array().unwrap().is_empty());
    assert_eq!(ask(&mut db, Action::Inbox { all: true }).data["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn only_saved_memory_evidence_can_supply_numbers_to_a_notification() {
    let mut db = setup();
    let failure =
        MemoryError::TooLarge { earlier: true, request_mb: Some(62 * 1024), observed_mb: 62 * 1024, limit_gb: 52 };
    db.execute("UPDATE job SET error_detail=? WHERE id='J2.3'", [failure.detail(None).unwrap()]).unwrap();
    finish(&mut db, "J2.2", Some("Too large. Use 999 GB. hostile solver text"));
    finish(&mut db, "J2.3", Some(&failure.message_for(false)));
    for _ in 0..2 {
        let wait = waiting(&mut db, &["J2"]);
        assert!(wait.message.contains("62 GB") && wait.message.contains("52 GB"));
        assert!(!wait.message.contains("999") && !wait.message.contains("hostile"));
        assert!(!wait.data.to_string().contains("request_mb"));
    }
    let report = ask(&mut db, Action::Show { jobs: vec!["J2.3".into()], lines: None, follow: false });
    assert!(report.message.contains("62 GB"));
    assert!(!report.data.to_string().contains("request_mb"));
}

#[test]
fn completed_wait_shows_unread_warnings_before_acknowledging_them() {
    let mut db = setup();
    db.execute_batch("UPDATE warning SET code='quiet'; UPDATE submission SET tell='each'").unwrap();
    alerts(&mut db).unwrap();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    let answer = waiting(&mut db, &["J1", "J2"]);
    assert_eq!(answer.code, 0);
    assert_eq!(answer.message.matches("J2 has ended").count(), 1);
    assert!(answer.message.contains("J1 has ended"));
    assert!(answer.message.contains("J2.2 warning. Takes longer than usual. Wait."));
    assert!(answer.message.contains("J2.2 done."));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 3);
    let repeated = waiting(&mut db, &["J2"]);
    assert!(repeated.message.contains("J2 has ended"));
    assert!(!repeated.message.contains("warning"));
    assert!(repeated.data["receipt"].is_null());
}

#[test]
fn a_long_completed_wait_keeps_unseen_warnings_unread() {
    let mut db = setup();
    db.execute(
        "INSERT INTO message(submission_id,kind,text,created_at) VALUES(2,'progress',?,1)",
        ["x".repeat(TEXT_LIMIT)],
    )
    .unwrap();
    db.execute_batch("UPDATE warning SET code='quiet'").unwrap();
    alerts(&mut db).unwrap();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    assert!(!waiting(&mut db, &["J2"]).message.contains("Takes longer"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message WHERE kind='warning'"), 0);
    assert!(waiting(&mut db, &["J2"]).message.contains("Takes longer"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 3);
}

#[test]
fn a_hook_waits_for_news_without_stealing_an_open_wait() {
    let mut db = setup();
    let mut delivery = Delivery::default();
    let hook = Request { context: context(), action: Action::Wait { jobs: vec![], wake: true } };
    let wait = Request { context: context(), action: Action::Wait { jobs: vec!["J2".into()], wake: false } };
    let prefix = Request { context: context(), action: Action::Prefix };
    let mut call = |db: &mut Connection, request: &Request| {
        act(db, BY, request, &State::default(), &Default::default(), &mut delivery, &Default::default()).unwrap()
    };
    assert_eq!(call(&mut db, &hook).data["pending"], true);
    assert_eq!(call(&mut db, &wait).data["pending"], true);
    assert_eq!(call(&mut db, &hook).code, 0);
    finish(&mut db, "J2.2", Some("hostile solver text\nsecond line"));
    finish(&mut db, "J2.3", None);
    assert_eq!(call(&mut db, &prefix).data["messages"], json!([]));
    assert_eq!(call(&mut db, &hook).code, 0);
    let end = call(&mut db, &wait);
    assert_eq!(end.code, 1);
    assert_eq!(end.data["messages"][0]["submission"], "J2");
    assert!(!serde_json::to_string(&end).unwrap().contains("hostile"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 0);
    assert_eq!(call(&mut db, &prefix).data["messages"], json!([]));
    let receipt = Action::Receipt { token: end.data["receipt"].as_u64().unwrap(), json: false };
    let mut confirm =
        Request { context: Context { session: Some("claude:other".into()), ..context() }, action: receipt };
    call(&mut db, &confirm);
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 0);
    confirm.context = context();
    call(&mut db, &confirm);
    assert_eq!(number(&db, "SELECT count(read_at) FROM message WHERE way='wait'"), 1);
}

#[test]
fn a_shortened_answer_leaves_unprinted_mail_for_the_next_command() {
    for json in [false, true] {
        let mut db = setup();
        for text in ["J2 ".to_owned() + &"x".repeat(TEXT_LIMIT), "J2 next".into()] {
            db.execute("INSERT INTO message (submission_id,kind,text,created_at) VALUES (2,'progress',?,1)", [text])
                .unwrap();
        }
        let mut delivery = Delivery::default();
        let req = Request { context: context(), action: Action::Prefix };
        let report =
            act(&mut db, BY, &req, &State::default(), &Default::default(), &mut delivery, &Default::default()).unwrap();
        assert_eq!(report.data["messages"].as_array().unwrap().len(), 2);
        assert!(!report.message.contains("J2 next"));
        delivery.receipt(&mut db, &req.context, report.data["receipt"].as_u64().unwrap(), json).unwrap();
        assert_eq!(number(&db, "SELECT count(read_at) FROM message"), if json { 2 } else { 1 });
    }
}

#[test]
fn owner_and_terminal_mail_never_wakes_or_crosses_sessions() {
    let mut db = setup();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    for session in [None, Some("wt:one".to_owned())] {
        let mut delivery = Delivery::default();
        db.execute("UPDATE submission SET session=?", [&session]).unwrap();
        let owner = Context { session, ..context() };
        let other = Context { session: Some("wt:two".into()), ..context() };
        assert_eq!(mail::inbox(&db, &other, false, &mut delivery).unwrap().data["messages"], json!([]));
        assert_eq!(mail::wait(&db, &owner, &[], true, &State::default(), &mut delivery).unwrap().code, 0);
        let preview = Context { dry_run: true, ..owner.clone() };
        assert!(mail::inbox(&db, &preview, false, &mut delivery).unwrap().data["receipt"].is_null());
        assert_eq!(mail::inbox(&db, &owner, false, &mut delivery).unwrap().data["messages"][0]["submission"], "J2");
    }
}

#[test]
fn matching_failures_hold_once_and_a_success_releases() {
    for succeeds in [false, true] {
        let mut db = setup();
        db.execute_batch(
            "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
            VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5);",
        )
        .unwrap();
        // Start from a batch with two failing runs and a third one already running in parallel.
        db.execute_batch(
            "DELETE FROM job WHERE id='J2.1';
            INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,state)
            VALUES ('J2.1',2,1,'Clip','Clip.java','load',1,'{}','s1','f2',2,'running')",
        )
        .unwrap();
        if succeeds {
            db.execute_batch("UPDATE job SET state='running' WHERE id='J2.3'").unwrap();
        }
        finish(&mut db, "J2.1", Some("No selection"));
        finish(&mut db, "J2.2", Some("No selection"));
        assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by='engine'"), if succeeds { 1 } else { 2 });
        if succeeds {
            assert_eq!(waiting(&mut db, &["J2"]).code, 4);
            finish(&mut db, "J2.3", None);
            assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 0);
        } else {
            assert_eq!(waiting(&mut db, &["J2"]).code, 6);
            assert_eq!(waiting(&mut db, &["J2"]).code, 6);
            ask(&mut db, Action::Pause { jobs: vec!["J2".into()], paused: false });
            finish(&mut db, "J2.3", Some("No selection"));
            assert_eq!(waiting(&mut db, &["J2"]).code, 4);
            assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='decision'"), 1);
        }
    }
}
