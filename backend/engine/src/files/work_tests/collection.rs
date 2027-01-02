fn number_job(c: &Case, job: &str, id: &str) {
    let mut spec = comsolq_shared::experiment::ExperimentSpec::parse(id).unwrap();
    spec.name = if job == "J1" { "fan-noise" } else { "snap-clip" }.into();
    let experiment = crate::experiments::resolve(&c.db, &spec, job).unwrap();
    c.db.execute("UPDATE job SET experiment_id=? WHERE id=?", params![experiment, job]).unwrap();
}

#[test]
fn experiment_search_matches_only_the_numbered_members_and_keeps_job_paths() {
    use comsolq_shared::files::Search;
    let mut c = Case::new();
    super::track(&c.db).unwrap();
    let mut folders = super::read(&c.db).unwrap();
    number_job(&c, "J2.1", "SC8.1.1");
    number_job(&c, "J2.2", "SC8.1.10");
    super::refresh(&c.db, &mut folders).unwrap();
    let batch = folders.iter().find(|f| f.id == "J2").unwrap();
    let search = Search::new(batch, &["sc8.1.1".into(), "force".into()]);
    let files = super::inside(&c.db, &batch.id).unwrap();
    let matches: Vec<_> = files.iter().filter(|file| search.accepts(file)).collect();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].name, "J2.1/force.csv");
    assert_eq!(batch.experiment_for(matches[0]).unwrap().display_id, "SC8.1.1-W");

    let report = c.run(c.fetch("J2", false)).unwrap();
    assert_eq!(report.data["experiments"]["J2.1"]["id"], "SC8.1.1");
    let out = c.root.join("out");
    let manifest = fs::read(out.join("J2.1/experiment.json")).unwrap();
    let archived: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(archived["id"], "J2.1");
    assert_eq!(archived["displayId"], "SC8.1.1-W");
    assert_eq!(archived["experiment"], report.data["experiments"]["J2.1"]);
    assert!(out.join("J2.1/force.csv").exists());
    assert!(!out.join("J2.2").exists());
}

#[test]
fn numbered_fetch_stages_the_sidecar_before_publishing_any_outputs() {
    let mut c = Case::new();
    number_job(&c, "J1", "FN1.1.1");
    let out = c.root.join("out");
    let sidecar = out.join("experiment.json");
    fs::create_dir(&out).unwrap();
    fs::write(&sidecar, "unrelated").unwrap();
    assert!(c.run(c.fetch("J1", false)).unwrap_err().to_string().contains("experiment.json"));
    assert!(!out.join("a.csv").exists());
    assert_eq!(fs::read_to_string(&sidecar).unwrap(), "unrelated");
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 0);
    c.ctx.dry_run = true;
    c.run(c.fetch("J1", true)).unwrap();
    assert_eq!(fs::read_to_string(&sidecar).unwrap(), "unrelated");
    c.ctx.dry_run = false;
    c.run(c.fetch("J1", true)).unwrap();
    c.run(c.fetch("J1", false)).unwrap();
    let saved = fs::read(&sidecar).unwrap();
    c.add(1, "J1", "experiment.json");
    assert!(c.run(c.fetch("J1", true)).is_err());
    assert_eq!(fs::read(sidecar).unwrap(), saved);
}

#[test]
fn a_finished_python_member_can_be_fetched_before_its_batch_ends() -> Result<()> {
    let mut c = Case::new();
    c.db.execute(
        "UPDATE job SET script='force.py',python='{}',params=json_object('seed_id','00'||run) WHERE submission_id=2",
        [],
    )?;
    let report = c.run(c.fetch("J2.1", false))?;
    assert_eq!(report.code, 0);
    let out = c.root.join("out");
    assert_eq!(fs::read_to_string(out.join("J2.1/force.csv"))?, "J2.1");
    assert!(!out.join("J2.2").exists());
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 1);
    let rows = csv::Reader::from_path(out.join("runs.csv"))?.records().collect::<csv::Result<Vec<_>>>()?;
    assert_eq!(rows.len(), 1);
    assert_eq!((&rows[0][0], &rows[0][1], &rows[0][2]), ("J2.1", "force.py", "done"));
    assert_eq!(rows[0].get(4), Some(r#"{"seed_id":"001"}"#));
    Ok(())
}

#[test]
fn partial_collection_changes_the_folder_even_when_other_results_are_unfetched() {
    let mut c = Case::new();
    let batch = |c: &Case| super::read(&c.db).unwrap().into_iter().find(|f| f.id == "J2").unwrap();
    let before = batch(&c);
    assert_eq!(before.unfetched_count, 2);
    c.run(c.fetch("J2.1", false)).unwrap();
    let after = batch(&c);
    assert_eq!(after.unfetched_count, 1);
    assert!(before.unfetched && after.unfetched);
    assert_eq!((before.sizes, before.files), (after.sizes, after.files));
    assert_ne!(before, after);
}

#[test]
fn fetching_checks_all_conflicts_and_marks_only_verified_copies() {
    let mut c = Case::new();
    c.ctx.dry_run = true;
    c.run(c.fetch("J1", false)).unwrap();
    let out = c.root.join("out");
    assert!(!out.exists());
    c.ctx.dry_run = false;
    fs::create_dir(&out).unwrap();
    fs::write(out.join("b.csv"), "old").unwrap();
    assert!(c.run(c.fetch("J1", false)).unwrap_err().to_string().contains("b.csv"));
    assert!(!out.join("a.csv").exists());
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    c.run(c.fetch("J1", true)).unwrap();
    c.run(c.fetch("J1", false)).unwrap();
    assert_eq!(fs::read_to_string(out.join("b.csv")).unwrap(), "J1");
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 2);
    let action = c.clean(&["J1", "J2"], false);
    c.ctx.dry_run = true;
    let preview = c.run(action.clone()).unwrap();
    assert_eq!(preview.data["bytes"], 4);
    assert!(preview.message.contains("unfinished"));
    c.ctx.dry_run = false;
    let result = c.run(action).unwrap();
    assert_eq!(preview.data["files"], result.data["files"]);
    assert!(out.join("a.csv").exists());
    assert!(!c.root.join("jobs/J1/results/a.csv").exists());
    assert!(c.root.join("jobs/J2/results/J2.1/force.csv").exists());
    c.restore(result.undo.unwrap()).unwrap();
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='ready'"), 4);
}

#[test]
fn the_batch_table_merges_and_only_named_unfinished_runs_are_copied() {
    let mut c = Case::new();
    assert_eq!(c.run(c.fetch("J2", false)).unwrap().code, 4);
    let out = c.root.join("out");
    assert!(out.join("J2.1/force.csv").exists());
    assert!(!out.join("J2.2").exists());
    c.db.execute("UPDATE job SET state='failed', error_title='Stopped early', ended_at=80000 WHERE id='J2.2'", [])
        .unwrap();
    assert_eq!(c.run(c.fetch("J2", false)).unwrap().code, 1);
    assert!(!out.join("J2.2").exists());
    let report = c.run(c.fetch("J2.2", false)).unwrap();
    assert!(report.message.contains("unfinished"));
    assert!(out.join("J2.2/force.csv").exists());
    let rows =
        csv::Reader::from_path(out.join("runs.csv")).unwrap().records().collect::<csv::Result<Vec<_>>>().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|row| &row[0] == "J2.2" && &row[2] == "failed"));
    fs::write(out.join("runs.csv"), "unrelated data").unwrap();
    assert!(c.run(c.fetch("J2.1", true)).is_err());
    assert_eq!(fs::read_to_string(out.join("runs.csv")).unwrap(), "unrelated data");
}

#[test]
fn an_old_run_number_fetches_its_failed_replacements_model_but_a_batch_skips_it() {
    let mut c = with_replacement();
    let model = |job: &str| Action::Fetch {
        jobs: vec![job.into()],
        kinds: vec![Kind::Model],
        to: c.root.join("out").display().to_string(),
        replace: false,
    };
    let batch = model("J2");
    let run = model("J2.2");
    let result = c.run(batch).unwrap();
    assert_eq!(result.code, 1);
    assert!(result.message.contains("J3 failed, unfinished, left out"));
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 0);
    let result = c.run(run).unwrap();
    assert_eq!(result.code, 1);
    assert_eq!(fs::read_to_string(c.root.join("out/partial.mph")).unwrap(), "partial");
    assert_eq!(c.count("SELECT count(fetched_at) FROM file WHERE job_id='J3'"), 1);
}

#[test]
fn listing_uses_real_timestamps_and_keeps_missing_paths_unknown() {
    let case = Case::new();
    let path = case.root.join("jobs/J1/results/a.csv");
    let info = fs::metadata(&path).unwrap();
    let stamp = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let listing = || {
        let answer = super::act(&case.db, comsolq_shared::files::Request::Details { folder: "J1".into() }).unwrap();
        let comsolq_shared::Answer::Folder { mut files, .. } = answer else { panic!() };
        files.remove(0)
    };
    let file = listing();
    assert_eq!(file.modified_at, Some(stamp(info.modified().unwrap())));
    assert_eq!(file.created_at, info.created().ok().map(stamp));
    fs::remove_file(path).unwrap();
    let missing = listing();
    assert_eq!((missing.created_at, missing.modified_at), (None, None));
}
