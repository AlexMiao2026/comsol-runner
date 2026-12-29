#[test]
fn clean_requires_the_verified_contents_of_even_an_unhashed_log() {
    let mut c = Case::new();
    let logs = c.root.join("jobs/J1/logs");
    fs::create_dir(&logs).unwrap();
    let file = logs.join("run.log");
    fs::write(&file, "first").unwrap();
    c.db.execute(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes)
                  VALUES(1,'logs','run.log','J1','ready',5)",
        [],
    )
    .unwrap();
    let mut clean = c.clean(&["J1"], true);
    let Action::Clean { kinds, .. } = &mut clean else { panic!() };
    kinds.push(Kind::Logs);
    let checked = c.confirmed(clean.clone());
    let modified = file.metadata().unwrap().modified().unwrap();
    fs::write(&file, "other").unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert_eq!(file.metadata().unwrap().modified().unwrap(), modified);
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    let checked = c.confirmed(clean.clone());
    fs::rename(&file, logs.join("previous.log")).unwrap();
    fs::write(&file, "other").unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='ready'"), 5);
    assert!(c.root.join("jobs/J1/results/a.csv").exists());
    let checked = c.confirmed(clean);
    let done = c.run(checked).unwrap();
    assert!(!file.exists());
    c.restore(done.undo.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "other");
}

#[test]
fn a_clean_preview_cannot_expand_its_scope_or_bypass_ownership() {
    let mut c = Case::new();
    let checked = c.confirmed(c.clean(&["J1"], true));
    let mut changed = checked.clone();
    let Action::Clean { kinds, .. } = &mut changed else { panic!() };
    kinds.push(Kind::Other);
    assert!(c.run(changed).unwrap_err().to_string().contains("Preview again"));
    let project = c.ctx.project.clone();
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    assert!(c.run(checked.clone()).unwrap_err().to_string().contains("--any"));
    c.ctx.project = project;
    c.add(1, "J1", "new.csv");
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    let checked = c.confirmed(c.clean(&["J1"], true));
    c.db.execute("UPDATE file SET fetched_at=1 WHERE path='b.csv'", []).unwrap();
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    assert_eq!(fs::read_dir(c.root.join("jobs/J1/results")).unwrap().count(), 3);
}

#[test]
fn cleaning_a_batch_or_run_only_touches_its_own_folder_even_after_a_rerun() {
    let mut c = with_replacement();
    let old = c.root.join("jobs/J2/model/J2.2/partial.mph");
    let replacement = c.root.join("jobs/J3/model/partial.mph");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "old").unwrap();
    c.db.execute(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes,sha256)
         VALUES(2,'model','J2.2/partial.mph','J2.2','ready',3,?)",
        [format!("{:x}", Sha256::digest("old"))],
    )
    .unwrap();
    let clean = |id: &str| Action::Clean {
        files: None,
        jobs: vec![id.into()],
        kinds: vec![Kind::Model],
        older_seconds: None,
        unfetched: false,
        preview: None,
    };
    assert!(c.run(clean("J2")).unwrap().undo.is_none());
    c.db.execute("UPDATE job SET state='stopped',ended_at=99000 WHERE id='J2.3'", []).unwrap();
    let folders = super::read(&c.db).unwrap();
    let batch = folders.iter().find(|f| f.id == "J2").unwrap();
    assert_eq!((batch.runs, batch.open, batch.sizes.model), (3, false, 3.0 / super::MB));
    for id in ["J2", "J2.2"] {
        let checked = c.confirmed(clean(id));
        let report = c.run(checked).unwrap();
        assert_eq!(report.data["files"], serde_json::json!(["J2/model/J2.2/partial.mph"]));
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(&replacement).unwrap(), "partial");
        c.restore(report.undo.unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "old");
    }
}

#[test]
fn exact_clean_requires_a_preview_and_cannot_reach_a_sibling_or_a_different_run() {
    let mut c = Case::new();
    let exact = |paths: &[&str]| Action::Clean {
        jobs: vec![],
        kinds: vec![],
        older_seconds: None,
        unfetched: true,
        preview: None,
        files: Some(paths.iter().map(|p| p.to_string()).collect()),
    };
    let a = "J2/results/J2.1/force.csv";
    let b = "J2/results/J2.2/force.csv";
    assert!(c.run(exact(&[a])).is_err());
    c.ctx.dry_run = true;
    assert!(c.run(exact(&[a])).is_err());
    c.db.execute("UPDATE job SET state='stopped', ended_at=99000 WHERE ended_at IS NULL", []).unwrap();
    for paths in [&[][..], &[a, a], &["J2/results/../x"], &["J2/results/force.csv"]] {
        assert!(c.run(exact(paths)).is_err());
    }
    let mut broad = exact(&[a]);
    let Action::Clean { jobs, kinds, .. } = &mut broad else { panic!() };
    jobs.push("J2".into());
    kinds.push(Kind::Results);
    assert!(c.run(broad).is_err());
    let mut protected = exact(&[a]);
    let Action::Clean { unfetched, .. } = &mut protected else { panic!() };
    *unfetched = false;
    assert_eq!(c.run(protected).unwrap().data["files"], serde_json::json!([]));
    let confirmed = c.confirmed(exact(&[a]));
    let mut swapped = confirmed.clone();
    let Action::Clean { files, .. } = &mut swapped else { panic!() };
    *files = Some(vec![b.into()]);
    assert!(c.run(swapped).unwrap_err().to_string().contains("Preview again"));
    let report = c.run(confirmed).unwrap();
    assert_eq!(report.data["files"], serde_json::json!([a]));
    assert!(!c.root.join("jobs").join(a).exists());
    assert!(c.root.join("jobs").join(b).exists());
    c.restore(report.undo.unwrap()).unwrap();
    assert!(c.root.join("jobs").join(a).exists());
}
