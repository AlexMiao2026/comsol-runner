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
            let error = act(&mut db, BY, &request, &State::default(), &Default::default(), &mut Delivery::default())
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
