#[test]
fn cutoff_requires_an_explicit_edit_and_survives_moves() -> Result<()> {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=0 WHERE id='J2.2'")?;
    let first =
        Action::Move { jobs: vec!["J2.3".into()], place: Place::First, priority: None, expected: None, machine: None };
    let req = Request { context: context(), action: first.clone() };
    let error = edit::change(&mut db, BY, &req, &State::default(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("Choose Cutoff explicitly"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    let change = Changes { priority: Some(Priority::Cutoff), ..Changes::default() };
    let edit = ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change });
    let moved = ask(&mut db, first);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 0);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.3'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 4);
    back(&mut db, &moved)?;
    back(&mut db, &edit)?;
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    Ok(())
}

#[test]
fn explicit_moves_preview_both_sides_of_a_priority_boundary_and_undo() -> Result<()> {
    let mut db = setup();
    db.execute_batch(
        "UPDATE job SET state='waiting', priority=0 WHERE id='J2.2';
         INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,priority)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5,3);",
    )?;
    let state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let movement = |place, priority| Action::Move {
        jobs: vec!["J2.4".into()],
        place,
        priority: Some(priority),
        expected: Some(WaitingOrder::of(&state)),
        machine: None,
    };
    let mut req = Request {
        context: Context { dry_run: true, ..context() },
        action: movement(Place::After("J2.2".into()), Priority::Cutoff),
    };
    let preview = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert!(preview.message.contains("interrupt"));
    assert_eq!(preview.data["priority"], "cutoff");
    assert_eq!(preview.data["place"], 2);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 3);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    req.context.dry_run = false;
    let report = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 0);
    back(&mut db, &report)?;
    req.action = movement(Place::Before("J2.3".into()), Priority::Medium);
    let report = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(report.data["place"], 2);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 2);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.4'"), 4);
    back(&mut db, &report)?;
    req.action = movement(Place::Before("J2.3".into()), Priority::Low);
    let error = edit::change(&mut db, BY, &req, &state, &Default::default()).unwrap_err();
    assert!(error.to_string().contains("different priority"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.4'"), 5);
    Ok(())
}

#[test]
fn a_changed_target_between_preview_and_drop_blocks_the_move() -> Result<()> {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=0 WHERE id='J2.2'")?;
    let state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let mut req = Request {
        context: Context { dry_run: true, ..context() },
        action: Action::Move {
            jobs: vec!["J2.3".into()],
            place: Place::Before("J2.2".into()),
            priority: Some(Priority::Cutoff),
            expected: Some(WaitingOrder::of(&state)),
            machine: None,
        },
    };
    let preview = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(preview.data["place"], 1);
    db.execute_batch("UPDATE job SET priority=1 WHERE id='J2.2'")?;
    let current = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    req.context.dry_run = false;
    let error = edit::change(&mut db, BY, &req, &current, &Default::default()).unwrap_err();
    assert!(error.to_string().contains("queue changed"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    Ok(())
}

#[test]
fn moves_preserve_queue_order_and_are_guarded_after_start() {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=1 WHERE id='J2.2'").unwrap();
    let action = Action::Move {
        jobs: vec!["J2.3".into()],
        place: Place::Before("J2.2".into()),
        priority: None,
        expected: None,
        machine: None,
    };
    let report = ask(&mut db, action);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 1);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.3'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 4);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 3);
    let paused = ask(&mut db, Action::Pause { jobs: vec!["J2".into()], paused: true });
    db.execute_batch("UPDATE job SET state='running',paused_by=NULL WHERE id='J2.3'").unwrap();
    assert!(back(&mut db, &paused).is_err());
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 1);
}

#[test]
fn moves_keep_the_order_of_runs_that_can_return_after_cutoff() -> Result<()> {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,priority)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5,2),
                ('J2.5',2,5,'Clip','Clip.java','load',1,'{}','s6','f6',9,1);",
    )?;
    let positions = |db: &Connection| {
        db.prepare("SELECT place FROM job WHERE ended_at IS NULL ORDER BY run")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let action = Action::Move {
        jobs: vec!["J2.4".into()],
        place: Place::Before("J2.3".into()),
        priority: None,
        expected: None,
        machine: None,
    };
    let report = ask(&mut db, action.clone());
    assert_eq!(positions(&db), [3, 5, 4, 9]);
    back(&mut db, &report)?;
    assert_eq!(positions(&db), [3, 4, 5, 9]);

    // A smaller job could have started while an older one waited for room.
    db.execute_batch("UPDATE job SET place=2 WHERE id='J2.3'; UPDATE job SET state='stopping' WHERE id='J2.2'")?;
    let report = ask(&mut db, action);
    assert_eq!(positions(&db), [5, 3, 2, 9]);
    back(&mut db, &report)?;
    assert_eq!(positions(&db), [3, 2, 5, 9]);
    Ok(())
}
