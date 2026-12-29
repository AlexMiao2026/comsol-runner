#[test]
fn undo_checks_the_project_and_verifies_trash_without_moving_it_during_a_preview() {
    let mut c = Case::new();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    for dry_run in [false, true] {
        c.ctx.dry_run = dry_run;
        assert!(c.restore(event).unwrap_err().to_string().contains("--any"));
    }
    c.ctx.any = true;
    c.restore(event).unwrap();
    assert_eq!(c.count("SELECT count(*) FROM event"), 1);
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='deleted'"), 2);
    let original = c.root.join("jobs/J1/results/a.csv");
    assert!(!original.exists());
    fs::write(&original, "new").unwrap();
    assert!(c.restore(event).is_err());
    fs::remove_file(&original).unwrap();
    c.ctx.dry_run = false;
    c.restore(event).unwrap();
    assert_eq!(fs::read_to_string(original).unwrap(), "J1");
}

#[test]
fn project_age_unfetched_and_stale_selection_are_checked_before_cleaning() {
    let mut c = Case::new();
    assert!(c.run(c.clean(&["J1"], false)).unwrap().undo.is_none());
    let request = Request { context: c.ctx.clone(), action: c.clean(&["J1"], true) };
    let prepared = prepare(resolve(&c.db, &request).unwrap()).unwrap();
    c.run(c.fetch("J1", false)).unwrap();
    assert!(commit(&mut c.db, BY, &request, prepared).is_err());
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    let mut older = c.clean(&[], true);
    if let Action::Clean { older_seconds, .. } = &mut older {
        *older_seconds = Some(60);
    }
    assert!(c.run(older.clone()).unwrap().undo.is_none());
    c.ctx.any = true;
    let event = c.run(older).unwrap().undo.unwrap();
    let a = c.root.join("jobs/J1/results/a.csv");
    let b = c.root.join("jobs/J1/results/b.csv");
    fs::write(&b, "new").unwrap();
    assert!(c.restore(event).is_err());
    assert!(!a.exists());
    assert_eq!(fs::read_to_string(&b).unwrap(), "new");
    fs::remove_file(b).unwrap();
    c.restore(event).unwrap();
    assert_eq!(fs::read_to_string(a).unwrap(), "J1");
}

#[test]
fn transaction_errors_roll_back_replacements_deletions_and_undo() {
    let mut c = Case::new();
    let out = c.root.join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("a.csv"), "old").unwrap();
    c.db.execute_batch(
        "CREATE TRIGGER reject BEFORE UPDATE ON file WHEN NEW.path='b.csv'
        BEGIN SELECT raise(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(c.run(c.fetch("J1", true)).is_err());
    assert_eq!(fs::read_to_string(out.join("a.csv")).unwrap(), "old");
    assert!(!out.join("b.csv").exists());
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    let a = c.root.join("jobs/J1/results/a.csv");
    assert!(a.exists());
    c.db.execute_batch("DROP TRIGGER reject").unwrap();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    c.db.execute_batch(
        "CREATE TRIGGER reject BEFORE UPDATE OF undone_at ON event
        BEGIN SELECT raise(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(c.restore(event).is_err());
    assert!(!a.exists());
    c.db.execute_batch("DROP TRIGGER reject").unwrap();
    c.restore(event).unwrap();
    assert!(a.exists());
}

#[test]
fn expiry_removes_only_the_files_of_that_cleaning_and_is_retryable() {
    let mut c = Case::new();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    let trash = c.root.join("jobs/J1/.trash");
    let first = trash.join(format!("{event}-0"));
    let second = trash.join(format!("{event}-1"));
    fs::write(trash.join("extra"), "unrelated").unwrap();
    expire(&mut c.db).unwrap();
    assert!(first.exists());
    let past = now() - 600001;
    c.db.execute("UPDATE event SET time=?1,before=json_set(before,'$.at',?1) WHERE id=?2", params![past, event])
        .unwrap();
    c.db.execute("UPDATE file SET deleted_at=? WHERE state='deleted'", [past]).unwrap();
    assert!(c.restore(event).is_err());
    fs::rename(&second, trash.join("saved")).unwrap();
    fs::write(&second, "replacement").unwrap();
    assert!(expire(&mut c.db).is_err());
    assert!(first.exists());
    fs::remove_file(&second).unwrap();
    fs::rename(trash.join("saved"), &second).unwrap();
    expire(&mut c.db).unwrap();
    assert!(!first.exists() && !second.exists());
    assert!(trash.join("extra").exists());
    assert_eq!(c.count("SELECT count(before) FROM event"), 0);
}
