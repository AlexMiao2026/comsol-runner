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

// Only the child runs with this variable set. Exit without unwinding the move guard.
pub(super) fn interrupt(stage: &str) {
    if std::env::var("COMSOLQ_TEST_MOVE_EXIT").as_deref() == Ok(stage) {
        std::process::exit(81);
    }
}

#[test]
#[ignore = "Run by the interrupted clean and undo tests in a private queue."]
fn move_child() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("COMSOLQ_HOME").unwrap());
    let mut db = crate::shared::database::open(&root)?;
    let request: Request = serde_json::from_str(&std::env::var("COMSOLQ_TEST_CLEAN")?)?;
    if std::env::var_os("COMSOLQ_TEST_UNDO").is_some() {
        let mut changes = Restored::default();
        history::undo(&mut db, BY, 1, &request.context, |tx, kind, before| {
            assert_eq!(kind, KIND);
            undo(tx, before, &mut changes, false)
        })?;
        changes.commit();
    } else {
        let prepared = prepare(resolve(&db, &request)?)?;
        commit(&mut db, BY, &request, prepared)?;
    }
    panic!("The requested interruption did not occur.");
}

fn interrupted(restore: bool, stage: &str) -> Result<Case> {
    let mut c = Case::new();
    let request = Request { context: c.ctx.clone(), action: c.confirmed(c.clean(&["J1"], true)) };
    c.db.execute("VACUUM INTO ?", [c.root.join("runner.db").to_str()])?;
    c.db = crate::shared::database::open(&c.root)?;
    if restore {
        assert_eq!(c.run(request.action.clone())?.undo, Some(1));
    }
    let trash = c.root.join("jobs/J1/.trash");
    fs::create_dir_all(&trash)?;
    fs::write(trash.join("extra"), "unrelated")?;
    c.db = Connection::open_in_memory()?;
    let mut child = std::process::Command::new(std::env::current_exe()?);
    child
        .args(["--ignored", "--exact", "files::work_tests::move_child"])
        .env("COMSOLQ_HOME", &c.root)
        .env("COMSOLQ_TEST_CLEAN", serde_json::to_string(&request)?)
        .env("COMSOLQ_TEST_MOVE_EXIT", stage);
    if restore {
        child.env("COMSOLQ_TEST_UNDO", "1");
    }
    let output = child.output()?;
    assert_eq!(output.status.code(), Some(81), "{output:?}");
    assert!(c.root.join("file-move.json").is_file());
    Ok(c)
}

#[test]
fn interrupted_clean_and_undo_reconcile_both_names_on_two_restarts() -> Result<()> {
    let mut mismatches = Vec::new();
    for restore in [false, true] {
        for stage in ["linked", "first", "last", "committed"] {
            let mut c = interrupted(restore, stage)?;
            let committed = stage == "committed";
            let deleted = committed != restore;
            let job = c.root.join("jobs/J1");
            let trash = job.join(".trash");
            let journal: serde_json::Value = serde_json::from_slice(&fs::read(c.root.join("file-move.json"))?)?;
            let at = journal["manifest"]["at"].as_i64().unwrap();
            if restore {
                assert_ne!(journal["manifest"]["operation"], journal["previous"]["operation"]);
            }
            for restart in 1..=2 {
                c.db = crate::shared::database::open(&c.root)?;
                super::recover(&c.db)?;
                assert!(!c.root.join("file-move.json").try_exists()?);
                let events = i64::from(restore) + i64::from(committed);
                assert_eq!(c.count("SELECT count(*) FROM event"), events);
                assert_eq!(c.count("SELECT count(undone_at) FROM event"), i64::from(events == 2));
                assert_eq!(c.count("SELECT count(*) FROM file WHERE state='deleted'"), if deleted { 2 } else { 0 });
                if events != 0 {
                    assert_eq!(at, c.count("SELECT time FROM event WHERE id=1"));
                    assert_eq!(at, c.count("SELECT json_extract(before,'$.at') FROM event WHERE id=1"));
                    if deleted {
                        assert_eq!(c.count("SELECT min(deleted_at) FROM file"), at);
                        assert_eq!(c.count("SELECT max(deleted_at) FROM file"), at);
                    }
                }
                assert_eq!(fs::read_to_string(trash.join("extra"))?, "unrelated");
                for (index, name) in ["a.csv", "b.csv"].iter().enumerate() {
                    let original = job.join("results").join(name);
                    let saved = trash.join(format!("1-{index}"));
                    let (present, absent) = if deleted { (saved, original) } else { (original, saved) };
                    if absent.try_exists()? || fs::read_to_string(present).ok().as_deref() != Some("J1") {
                        mismatches.push((restore, stage, restart, *name));
                    }
                }
            }
        }
    }
    assert!(mismatches.is_empty(), "Wrong paths (undo, stage, restart, file): {mismatches:?}");
    Ok(())
}

#[test]
fn interrupted_moves_keep_replacements_and_the_whole_manifest_until_a_conflict_is_resolved() -> Result<()> {
    for restore in [false, true] {
        let mut c = interrupted(restore, "last")?;
        let job = c.root.join("jobs/J1");
        let first = if restore { job.join("results/a.csv") } else { job.join(".trash/1-0") };
        let last = if restore { job.join("results/b.csv") } else { job.join(".trash/1-1") };
        let moved = job.join("saved");
        let modified = last.metadata()?.modified()?;
        fs::rename(&last, &moved)?;
        fs::write(&last, "J1")?;
        fs::File::options().write(true).open(&last)?.set_modified(modified)?;
        for restart in 0..2 {
            c.db = crate::shared::database::open(&c.root)?;
            assert!(super::recover(&c.db).is_err());
            assert!(expire(&mut c.db).is_err());
            assert!(c.root.join("file-move.json").is_file());
            assert_eq!(fs::read_to_string(&last)?, "J1");
            assert_eq!(fs::read_to_string(&first)?, "J1");
            assert_eq!(fs::read_to_string(&moved)?, "J1");
            assert_eq!(fs::read_to_string(job.join(".trash/extra"))?, "unrelated");
            if !restore && restart == 0 {
                let tx = c.db.transaction()?;
                assert_eq!(history::record(&tx, BY, "queue", "Paused.", None)?, 1);
                tx.commit()?;
            }
        }
        fs::remove_file(&last)?;
        fs::rename(&moved, &last)?;
        if restore {
            c.db.execute_batch(
                "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
                 VALUES ('J1.1',1,1,'Blade modes','Blade.java','eigen',0,'{}','s1','f5',5);",
            )?;
            assert!(super::recover(&c.db).is_err());
            assert!(first.is_file() && last.is_file());
            c.db.execute("DELETE FROM job WHERE id='J1.1'", [])?;
        }
        super::recover(&c.db)?;
        assert!(!first.try_exists()? && !last.try_exists()?);
    }
    Ok(())
}

#[test]
fn interrupted_links_require_both_names_the_same_contents_and_the_same_owner() -> Result<()> {
    let mut c = interrupted(false, "linked")?;
    c.db = crate::shared::database::open(&c.root)?;
    let job = c.root.join("jobs/J1");
    let original = job.join("results/a.csv");
    let saved = job.join(".trash/1-0");
    let extra = job.join("elsewhere");
    fs::hard_link(&saved, &extra)?;
    assert!(super::recover(&c.db).is_err());
    assert!(original.exists() && saved.exists() && extra.exists());
    fs::remove_file(extra)?;
    let modified = saved.metadata()?.modified()?;
    for contents in ["J2", "J1"] {
        fs::write(&saved, contents)?;
        fs::File::options().write(true).open(&saved)?.set_modified(modified)?;
        if contents == "J2" {
            assert!(super::recover(&c.db).is_err());
            assert!(original.exists() && saved.exists());
        }
    }
    c.db.execute("UPDATE submission_source SET root='elsewhere' WHERE submission_id=1", [])?;
    assert!(super::recover(&c.db).is_err());
    assert!(original.exists() && saved.exists());
    c.db.execute("UPDATE submission_source SET root=? WHERE submission_id=1", [&c.ctx.project])?;
    c.db.execute("UPDATE file SET fetched_at=1 WHERE path='b.csv'", [])?;
    assert!(super::recover(&c.db).is_err());
    assert!(original.exists() && saved.exists());
    c.db.execute("UPDATE file SET fetched_at=NULL WHERE path='b.csv'", [])?;
    super::recover(&c.db)?;
    assert!(!saved.try_exists()?);
    assert_eq!(fs::read_to_string(original)?, "J1");
    Ok(())
}

#[test]
fn a_rolled_back_clean_does_not_reserve_the_next_event_number() -> Result<()> {
    let mut c = Case::new();
    c.db.execute("VACUUM INTO ?", [c.root.join("runner.db").to_str()])?;
    c.db = crate::shared::database::open(&c.root)?;
    c.db.execute_batch(
        "CREATE TRIGGER reject BEFORE UPDATE ON file WHEN NEW.path='b.csv'
         BEGIN SELECT raise(ABORT,'test'); END;",
    )?;
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    assert!(!c.root.join("file-move.json").try_exists()?);
    assert_eq!(fs::read_to_string(c.root.join("jobs/J1/results/a.csv"))?, "J1");
    c.db.execute_batch("DROP TRIGGER reject")?;
    let tx = c.db.transaction()?;
    assert_eq!(history::record(&tx, BY, "queue", "Paused.", None)?, 1);
    tx.commit()?;
    let event = c.run(c.clean(&["J1"], true))?.undo.unwrap();
    assert_eq!(event, 2);
    c.restore(event)?;
    assert!(!c.root.join("file-move.json").try_exists()?);
    Ok(())
}
