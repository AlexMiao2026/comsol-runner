use super::*;
use crate::shared::example;
use comsolq_engine::runs::command::{replay_home, required_replay_home};
use comsolq_shared::experiment::ExperimentSpec;
use comsolq_shared::python::{PythonEnvironment, PythonJob};
use comsolq_shared::work::{Changes, Choice, Context, Submit, Tell};
use serde_json::json;
use std::{fs, path::Path};

const SAMPLE: &str = include_str!("../../../../docs/agents/TipSweep.java");

pub(crate) fn submit(file: &Path) -> Submit {
    Submit {
        experiment: None,
        python: None,
        request_id: None,
        files: vec![file.display().to_string()],
        params: vec![("length".into(), "20[mm]".into())],
        each: vec![],
        runs: None,
        name: None,
        project: None,
        study: None,
        tell: Tell::First,
        again: false,
        change: Changes::default(),
    }
}

#[test]
fn project_name_keeps_the_folder_and_its_original_identity_by_default() -> Result<()> {
    for root in ["fan-noise", "helper:lab:/data/fan-noise/", r"helper:lab:D:\data\fan-noise"] {
        let context = Context { project: root.into(), ..Context::owner() };
        assert_eq!(batch::Project::new(&context, None)?.display_name(), "fan-noise");
        assert_eq!(batch::Project::new(&context, None)?.identity(), json!(root));
        assert_eq!(batch::Project::new(&context, Some("fan-noise"))?.identity(), json!(root));
        let named = batch::Project::new(&context, Some("  test Sonic  "))?;
        assert_eq!(named.display_name(), "test Sonic");
        assert_eq!(named.root, root);
        assert_eq!(named.identity(), json!([root, "test Sonic"]));
    }
    for name in ["", "  ", ".", "..", "wrong\nname", "../other", r"D:\other", "helper:lab"] {
        assert!(batch::Project::new(&Context::owner(), Some(name)).is_err());
    }
    Ok(())
}

#[test]
fn registered_name_keeps_each_root_and_paired_targets_must_be_distinct() -> Result<()> {
    let db = example::database();
    crate::experiments::register(&db, "FN", "fan-noise")?;
    let mut spec = ExperimentSpec::parse("fn8.1.1")?;
    let mut s = submit(Path::new("TipSweep.java"));
    s.experiment = Some(Box::new(spec.clone()));
    for root in [r"D:\data\local-copy", "helper:lab:/data/remote-copy/"] {
        let context = Context { project: root.into(), ..Context::owner() };
        let request = work::Request { context, action: Action::Submit(s.clone()) };
        let source = resolve_from(&db, &request, Intake::default())?;
        assert_eq!(source.project.display_name(), "fan-noise");
        assert_eq!(source.project.root, root);
    }
    spec.machines = vec!["win".into(), "Windows".into()];
    s.experiment = Some(Box::new(spec));
    let request = work::Request { context: Context::owner(), action: Action::Submit(s) };
    let error = resolve_from(&db, &request, Intake::default()).err().expect("duplicate computer");
    assert!(error.to_string().contains("Two names refer to win"));
    Ok(())
}

#[test]
fn order_csv_and_duplicates() -> Result<()> {
    let root = tempfile::tempdir()?;
    let csv = root.path().join("plan.csv");
    fs::write(&csv, "hmax,width\n1,2\n3,4\n")?;
    let mut s = submit(Path::new("TipSweep.java"));
    s.files.push("Tip.java".into());
    s.runs = Some(csv.display().to_string());
    s.each = vec![("height".into(), vec!["1".into(), "2".into()]), ("mesh".into(), vec!["a".into(), "b".into()])];
    let rows = batch::expand(&s)?;
    assert_eq!(rows.len(), 16);
    assert_eq!(rows[1].params[4].1, "b");
    assert_eq!(rows[2].params[3].1, "2");
    assert_eq!(rows[4].params[1].1, "3");
    assert_eq!(rows[8].file, Path::new("Tip.java"));
    s.each.push(("width".into(), vec!["x".into()]));
    assert!(batch::expand(&s).is_err());
    fs::write(&csv, "gap,hmax\n1\n")?;
    assert!(batch::expand(&s).is_err());
    Ok(())
}

#[test]
fn numbered_sweeps_keep_keys_out_of_model_params() -> Result<()> {
    let root = tempfile::tempdir()?;
    let csv = root.path().join("plan.csv");
    fs::write(&csv, "task_key,set_key,width\nclip,fine,2\nclip,coarse,4\n")?;
    let mut s = submit(Path::new("TipSweep.java"));
    s.runs = Some(csv.display().to_string());
    s.experiment = Some(Box::new(ExperimentSpec {
        code: "SC".into(),
        machines: vec!["win".into(), "mac".into()],
        ..Default::default()
    }));
    let rows = batch::expand(&s)?;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].target.as_deref(), Some("win"));
    assert_eq!(rows[1].target.as_deref(), Some("mac"));
    assert_eq!(rows[0].experiment, rows[1].experiment);
    assert_eq!(rows[0].params, [("length".into(), "20[mm]".into()), ("width".into(), "2".into())]);
    let spec = rows[2].experiment.as_ref().unwrap();
    assert_eq!(spec.task_key.as_deref(), Some("clip"));
    assert_eq!(spec.parameter_key.as_deref(), Some("coarse"));
    fs::write(&csv, "task_key,width\nclip,2\nclip,4\n")?;
    let first = batch::expand(&s)?;
    fs::write(&csv, "width,task_key\n4,clip\n2,clip\n")?;
    let second = batch::expand(&s)?;
    assert_eq!(first[0].experiment, second[2].experiment);
    assert_ne!(first[0].experiment, second[0].experiment);
    s.change.machine = Some(Choice::Auto);
    assert!(batch::expand(&s).is_err());
    s.experiment = None;
    assert_eq!(batch::expand(&s)?[0].params[2].0, "task_key");
    Ok(())
}

#[test]
fn script_checks_ignore_comments() -> Result<()> {
    for name in ["RUNNER.log", ".process.json", ".exports.json"] {
        assert!(check::file_name(name).is_err());
    }
    let settings = check::script(SAMPLE, "TipSweep")?;
    settings.validate(&[("length".into(), "1".into())], true)?;
    assert!(settings.validate(&[("leng".into(), "1".into())], true).is_err());
    for (old, new) in [
        ("ALL DONE", "OK /* ALL DONE */"),
        ("[config]", "setup"),
        ("public static void main", "public static void start"),
        ("import java.util.*;", "import java.io.File;"),
        ("import java.util.*;", "System /* ignored */ . getenv(\"x\");"),
    ] {
        assert!(check::script(&SAMPLE.replace(old, new), "TipSweep").is_err(), "{old}");
    }
    assert!(
        check::script(&SAMPLE.replace("tip.csv field.png", "../tip.csv"), "TipSweep")?.validate(&[], false).is_err()
    );
    assert!(
        check::script(&format!("{SAMPLE}\nModelUtil.remove(\"Model\");"), "TipSweep")?.validate(&[], true).is_err()
    );
    Ok(())
}

#[test]
fn standard_measurement() -> Result<()> {
    let report = measure::number(work::ModelKind::Sweep, 500000)?;
    assert!(report.data["compact"].as_f64().unwrap() > 16.);
    assert!(measure::number(work::ModelKind::Sweep, 0).is_err());
    Ok(())
}

const AUTHOR: history::By<'_> = history::By { who: "owner", command: None };

pub(super) fn perform(db: &mut Connection, machine: &Machine, request: &work::Request) -> Result<work::Report> {
    if matches!(request.action, Action::Measure(Measure::File { .. })) {
        let probe = measure::Probe::check(request, machine)?;
        if let Some(report) = probe.cached(db, request.context.dry_run)? {
            return Ok(report);
        }
        let fingerprint = probe.fingerprint.clone();
        let state = State { jobs: crate::queue::read(db)?.jobs, machines: vec![machine.clone()], ..State::default() };
        let inputs = comsolq_engine::schedule::Inputs { replay: replay_home()?.is_some(), ..Default::default() };
        if !machine.closed(0.).is_empty() {
            return Err(machine.closed(0.).into());
        }
        if !comsolq_engine::schedule::probe_fits(&state, &inputs, 1) {
            return Err("Needs 2 free cores.".into());
        }
        let reading = probe.run(&machine.comsol, &Default::default())?;
        let tx = db.transaction()?;
        reading.save(&tx, &fingerprint, AUTHOR, None)?;
        tx.commit()?;
        return Ok(reading.report);
    }
    let prepared = prepare(resolve(db, request)?, machine)?;
    commit(
        db,
        AUTHOR,
        request,
        prepared,
        &State { machines: vec![machine.clone()], ..State::default() },
        &Default::default(),
    )
}

pub(crate) fn local(folder: &Path) -> Machine {
    Machine {
        id: "win".into(),
        name: "Windows".into(),
        address: None,
        system: "Windows".into(),
        core_groups: Vec::new(),
        chip: "".into(),
        cores: 24,
        core_limit: 24,
        memory: 64,
        memory_mb: 64 * 1024,
        ram: None,
        commit: None,
        cpu_load: None,
        gpu_load: None,
        probe_memory: None,
        memory_limit: 52,
        thresholds: Default::default(),
        recording: Default::default(),
        gpu: None,
        gpu_allowed: false,
        disk: 100.,
        disk_total: 200.,
        disk_keep: 5,
        comsol: String::new(),
        version: "6.4".into(),
        folder: folder.display().to_string(),
        online: true,
        helper: None,
        paused: false,
        last_seen: 0.,
        ours: Default::default(),
        others: Default::default(),
        gpu_in_use: false,
    }
}

// Only the explicit replay check starts a child. An ordinary cargo test can never start a real compiler.
#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_submission() -> Result<()> {
    let home = required_replay_home()?;
    let root = tempfile::tempdir_in(home)?;
    let project = root.path().join("fan-noise");
    fs::create_dir(&project)?;
    let file = project.join("TipSweep.java");
    let script = format!("//RUN in ../curve.txt Helper.java\n//RUN memory 7\n{SAMPLE}");
    fs::write(&file, &script)?;
    fs::write(project.join("Helper.java"), "class Helper {}")?;
    fs::write(root.path().join("curve.txt"), "1,2")?;
    let jobs = root.path().join("jobs");
    let machine = local(&jobs);
    let mut db = example::database();
    let mut s = submit(&file);
    s.project = Some("test Sonic".into());
    s.each = vec![("hmax".into(), vec!["1".into(), "2".into()])];
    s.change.priority = Some(comsolq_shared::queue::Priority::Cutoff);
    db.execute("UPDATE job SET place=40 WHERE id='J2.2'", [])?;
    let mut request = work::Request {
        context: Context {
            project: project.canonicalize()?.display().to_string(),
            session: Some("test".into()),
            any: false,
            dry_run: true,
        },
        action: Action::Submit(s.clone()),
    };
    let counts = |db: &Connection| {
        ["submission", "job", "job_input", "file", "event"].map(|table| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get::<_, u32>(0)).unwrap()
        })
    };
    let before = counts(&db);
    let preview = perform(&mut db, &machine, &request)?;
    assert_eq!(preview.data["project"], "test Sonic");
    assert_eq!(preview.data["jobs"], json!(["J3.1", "J3.2"]));
    let first_plan = preview.data["plan"].as_array().unwrap().iter().find(|j| j["id"] == "J3.1").unwrap();
    assert_eq!(first_plan["priority"], "cutoff");
    assert_eq!(first_plan["order"], 41);
    for field in ["machine", "start", "end"] {
        assert!(first_plan[field].is_null(), "{first_plan}");
    }
    assert!(preview.message.contains("J3.1 Ready."), "{}", preview.message);
    assert_eq!(counts(&db), before);
    assert_eq!(fs::read_dir(&jobs)?.count(), 0);
    request.context.dry_run = false;
    let first = prepare(resolve(&db, &request)?, &machine)?;
    let second = prepare(resolve(&db, &request)?, &machine)?;
    fs::write(&file, "changed after submit")?;
    let report = commit(&mut db, AUTHOR, &request, first, &State::default(), &Default::default())?;
    assert_eq!(report.data["jobs"], json!(["J3.1", "J3.2"]));
    assert_eq!(
        db.query_row("SELECT count(*) FROM job WHERE submission_id=3 AND priority=0", [], |r| r.get::<_, u32>(0))?,
        2
    );
    let duplicate = commit(&mut db, AUTHOR, &request, second, &State::default(), &Default::default())?;
    assert_eq!(duplicate.data["id"], "J3");
    assert_eq!(duplicate.data["duplicates"], json!(["J3.1", "J3.2"]));
    assert_eq!(fs::read_to_string(jobs.join("J3/original/TipSweep.java"))?, script);
    assert!(jobs.join("J3/other/J3.1/TipSweep.class").is_file());
    assert!(jobs.join("J3/other/J3.2/Helper.class").is_file());
    assert_eq!(db.query_row("SELECT count(*) FROM file WHERE submission_id=3", [], |r| r.get::<_, i32>(0))?, 7);
    db.execute("UPDATE job SET state='running' WHERE id='J3.1'", [])?;
    request.action = Action::Again {
        jobs: vec!["J3.1".into()],
        change: Changes { cores: Some(Choice::Fixed(4)), ..Default::default() },
    };
    request.context.dry_run = true;
    let replacement = perform(&mut db, &machine, &request)?;
    assert_eq!(replacement.data["project"], "test Sonic");
    let plan = replacement.data["plan"].as_array().unwrap().iter().find(|j| j["id"] == "J4").unwrap();
    assert!(plan["start"].is_null());
    assert!(replacement.message.contains("J4 Waits for the previous run to stop."));
    assert_eq!(db.query_row("SELECT state FROM job WHERE id='J3.1'", [], |r| r.get::<_, String>(0))?, "running");
    request.context.dry_run = false;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J4");
    assert_eq!(db.query_row("SELECT state FROM job WHERE id='J3.1'", [], |r| r.get::<_, String>(0))?, "stopping");
    assert_eq!(
        db.query_row("SELECT again_of FROM job WHERE id='J4' AND asked_cores=4", [], |r| r.get::<_, String>(0))?,
        "J3.1"
    );
    assert!(jobs.join("J4/other/TipSweep.class").is_file());
    fs::write(&file, &script)?;
    s.each[0].1.push("3".into());
    request.action = Action::Submit(s.clone());
    let partial = perform(&mut db, &machine, &request)?;
    assert_eq!(partial.data["project"], "test Sonic");
    assert_eq!(partial.data["jobs"], json!(["J5"]));
    assert_eq!(partial.data["duplicates"], json!(["J4", "J3.2"]));
    s.project = Some("test others".into());
    request.action = Action::Submit(s.clone());
    let other = perform(&mut db, &machine, &request)?;
    assert_eq!(other.data["project"], "test others");
    assert_eq!(other.data["jobs"], json!(["J6.1", "J6.2", "J6.3"]));
    assert_eq!(perform(&mut db, &machine, &request)?.data["duplicates"], other.data["jobs"]);
    let queue = crate::queue::read(&db)?;
    let label = |id: &str| queue.jobs.iter().find(|job| job.id == id).unwrap().project.as_str();
    assert_eq!(label("J4"), "test Sonic");
    assert_eq!(label("J6.1"), "test others");
    request.action = Action::Again { jobs: vec!["J4".into(), "J6.1".into()], change: Changes::default() };
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("different projects"));
    s.change.cores = Some(Choice::Fixed(25));
    request.action = Action::Submit(s);
    assert!(perform(&mut db, &machine, &request).is_err());
    fs::write(&file, format!("//REPLAY compile-error\n{script}"))?;
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("does not compile"));
    assert_eq!(fs::read_dir(&jobs)?.count(), 4);
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_again_keeps_the_original_project_and_rejects_a_stale_history_number() -> Result<()> {
    let home = required_replay_home()?;
    let root = tempfile::tempdir_in(home)?;
    let project = root.path().join("fan-noise");
    fs::create_dir(&project)?;
    let file = project.join("TipSweep.java");
    fs::write(&file, SAMPLE)?;
    let machine = local(&root.path().join("jobs"));
    let mut db = example::database();
    let original = project.canonicalize()?.display().to_string();
    let mut request = work::Request {
        context: Context { project: original.clone(), any: false, ..Context::owner() },
        action: Action::Submit(submit(&file)),
    };
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J3");
    db.execute("UPDATE job SET state='stopped', ended_at=99000 WHERE id='J3'", [])?;
    request.context = Context::owner();
    let again = |id: &str| Action::Again { jobs: vec![id.into()], change: Changes::default() };
    request.action = again("J3");
    let in_flight = prepare(resolve(&db, &request)?, &machine)?;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J4");
    db.execute("UPDATE job SET state='running' WHERE id='J4'", [])?;
    assert!(commit(&mut db, AUTHOR, &request, in_flight, &State::default(), &Default::default()).is_err());
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("J3 was replaced by J4"));
    assert_eq!(db.query_row("SELECT state FROM job WHERE id='J4'", [], |r| r.get::<_, String>(0))?, "running");
    request.action = again("J4");
    request.context = Context { project: root.path().display().to_string(), any: false, ..Context::owner() };
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("--any"));
    request.context.any = true;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J5");
    assert_eq!(
        db.query_row("SELECT count(*) FROM submission_source WHERE root=?", [original], |r| r.get::<_, i64>(0))?,
        3
    );
    db.execute("INSERT INTO submission_source VALUES(1,?)", [&request.context.project])?;
    request.action = Action::Again { jobs: vec!["J5".into(), "J1".into()], change: Changes::default() };
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("different projects"));
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_model() -> Result<()> {
    let home = required_replay_home()?;
    let root = tempfile::tempdir_in(home)?;
    let file = root.path().join("plate.mph");
    fs::write(&file, "[parameter] length=60\n[study] std1 sweep 8\n[study] std2 eigen 1\n[file] tip.csv\n")?;
    let jobs = root.path().join("jobs");
    let machine = local(&jobs);
    let mut db = example::database();
    let mut s = submit(&file);
    let mut request = work::Request {
        context: Context {
            project: root.path().canonicalize()?.display().to_string(),
            session: None,
            any: false,
            dry_run: false,
        },
        action: Action::Submit(s.clone()),
    };
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("--study"));
    s.study = Some("std2".into());
    request.action = Action::Submit(s.clone());
    db.execute_batch(
        "CREATE TEMP TRIGGER abort_job BEFORE INSERT ON job BEGIN SELECT RAISE(ABORT,'test failure'); END;",
    )?;
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("test failure"));
    assert_eq!(fs::read_dir(&jobs)?.count(), 0);
    db.execute_batch("DROP TRIGGER abort_job;")?;
    fs::create_dir(jobs.join("J3"))?;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J4");
    assert!(jobs.join("J4/other/RunModel.class").is_file());
    request.action = Action::Measure(Measure::File {
        file: file.display().to_string(),
        params: s.params.clone(),
        study: s.study.clone(),
    });
    let mut queued = request.clone();
    let intake = crate::gateway::capture_work(&mut queued)?;
    let model = fs::read(&file)?;
    fs::remove_file(&file)?;
    let probe = measure::Probe::check_from(&queued, &machine, &intake)?;
    assert_eq!(probe.cached(&db, true)?.unwrap().data["study"], "std2");
    fs::write(&file, model)?;
    let measured = perform(&mut db, &machine, &request)?;
    assert_eq!(measured.data["measurement"], "mesh");
    assert_eq!(measured.data["kind"], "eigen");
    assert_eq!(measured.data["study"], "std2");
    assert_eq!(measured.data["unknowns"], 3402);
    db.execute_batch("UPDATE job SET state='running' WHERE id='J4';
        UPDATE job SET state='done', ended_at=2000, unknowns=100000 WHERE id='J4';
        INSERT INTO attempt (job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at,ended_at,peak_memory_mb)
        VALUES ('J4',1,'win','test',4,4096,'test',0,1000,2000,4096); UPDATE attempt SET stage='check',percent=100 WHERE job_id='J4';")?;
    let mut paused = machine.clone();
    paused.paused = true;
    let cached = perform(&mut db, &paused, &request)?;
    assert_eq!(cached.data["memory"], 6);
    assert_eq!(cached.data["measurement"], "history");
    assert_eq!(cached.data["unknowns"], 100000);
    fs::write(&file, format!("{}\n", fs::read_to_string(&file)?))?;
    assert!(perform(&mut db, &paused, &request).unwrap_err().to_string().contains("Takes no new jobs"));
    fs::copy(jobs.join("J4/original/plate.mph"), &file)?;
    s.again = true;
    request.action = Action::Submit(s);
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J5");
    db.execute_batch(
        "UPDATE job SET state='stopped',ended_at=4000 WHERE id='J5';
        UPDATE file SET state='deleted',deleted_at=5000,deleted_by='owner'
        WHERE submission_id=5 AND category='original';",
    )?;
    let snapshot = jobs.join("J5/original/plate.mph");
    let original = fs::read(&snapshot)?;
    fs::remove_file(snapshot)?;
    fs::write(&file, "modified")?;
    request.action = Action::Again { jobs: vec!["J5".into()], change: Changes::default() };
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("changed since"));
    fs::write(&file, &original)?;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J6");
    assert_eq!(fs::read(jobs.join("J6/original/plate.mph"))?, original);
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_size_only() -> Result<()> {
    let home = required_replay_home()?;
    let root = tempfile::tempdir_in(home)?;
    let file = root.path().join("TipSweep.java");
    let jobs = root.path().join("jobs");
    let mut machine = local(&jobs);
    let mut db = example::database();
    let mut request = work::Request {
        context: Context {
            project: root.path().canonicalize()?.display().to_string(),
            session: None,
            any: false,
            dry_run: true,
        },
        action: Action::Measure(Measure::File {
            file: file.display().to_string(),
            params: submit(&file).params,
            study: None,
        }),
    };
    fs::write(&file, format!("//REPLAY fail\n{SAMPLE}"))?;
    let before = db.total_changes();
    let preview = perform(&mut db, &machine, &request)?;
    assert_eq!(preview.data["measurement"], "preview");
    assert_eq!(db.total_changes(), before);
    request.context.dry_run = false;
    let error = perform(&mut db, &machine, &request).unwrap_err();
    assert!(error.to_string().contains("Entity has no selection"), "{error:?}");
    fs::write(&file, format!("//REPLAY no-size\n{SAMPLE}"))?;
    let error = perform(&mut db, &machine, &request).unwrap_err();
    assert!(error.to_string().contains("without reporting"), "{error:?}");
    fs::write(&file, format!("//RUN memory 7\n{SAMPLE}"))?;
    machine.core_limit = 9; // The example already has 8 cores booked.
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("2 free cores"));
    machine.core_limit = 10;
    let measured = perform(&mut db, &machine, &request)?;
    assert_eq!(measured.data["memory"], 7);
    assert_eq!(measured.data["elements"], 582);
    assert_eq!(measured.data["unknowns"], 3402);
    assert_eq!(measured.data["limits"]["cores"], 2);
    assert_eq!(measured.data["limits"]["memoryMb"], 4096);
    assert_eq!(measured.data["limits"]["timeoutSeconds"], 600);
    assert_eq!(measured.data["limits"]["hardCap"], cfg!(windows));
    assert_eq!(db.total_changes(), before + 2);
    machine.paused = true;
    let cached = perform(&mut db, &machine, &request)?;
    assert_eq!(cached.data["measurement"], "history");
    assert_eq!(cached.data["unknowns"], 3402);
    assert_eq!(fs::read_dir(&jobs)?.count(), 0);
    Ok(())
}

#[test]
fn retry_settings_follow_each_submission_and_explicit_rerun() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().canonicalize()?;
    let script = project.join("fan.py");
    fs::write(&script, "#RUN out result.json\n")?;
    let machine = local(&project.join("jobs"));
    let mut db = example::database();
    let mut submit = submit(&script);
    let context = Context { project: project.display().to_string(), ..Context::owner() };
    let send = |db: &mut Connection, action| -> Result<String> {
        let request = work::Request { context: context.clone(), action };
        Ok(perform(db, &machine, &request)?.data["id"].as_str().unwrap().to_owned())
    };
    let check = |db: &Connection, id: &str, expected: u32| -> Result<()> {
        assert_eq!(
            db.query_row("SELECT retry_limit FROM job WHERE id=? AND asked_machine IS NULL", [id], |r| r
                .get::<_, u32>(0))?,
            expected
        );
        Ok(())
    };
    let first = send(&mut db, Action::Submit(submit.clone()))?;
    check(&db, &first, 1)?;
    db.execute("INSERT INTO setting VALUES('default_retries','2')", [])?;
    submit.params = vec![("seed".into(), "2".into())];
    let next = send(&mut db, Action::Submit(submit.clone()))?;
    check(&db, &next, 2)?;
    submit.params = vec![("seed".into(), "3".into())];
    submit.change.retries = Some(0);
    let off = send(&mut db, Action::Submit(submit))?;
    check(&db, &off, 0)?;
    let again = send(&mut db, Action::Again { jobs: vec![off], change: Default::default() })?;
    check(&db, &again, 0)?;
    Ok(())
}

#[test]
fn python_header_and_cli_share_one_portable_input_contract() -> Result<()> {
    let options = PythonJob {
        environment: "science".into(),
        requires: vec!["NumPy".into()],
        inputs: vec!["shape.csv".into()],
        outputs: vec!["result*.json".into()],
    };
    let source = "\u{feff}#!/usr/bin/env python3\n#RUN requires scipy,numpy\n#RUN in helper.py shape.csv\n\
                  #RUN out image.png\ntext = '''\n#RUN in secret.txt\n'''";
    let settings = check::python(source, "fan.py", &options)?;
    settings.validate(&[("seed_id".into(), "007".into())], false)?;
    assert!(settings.validate(&[], true).is_err());
    let job = settings.python.as_ref().unwrap();
    assert_eq!(job.inputs, ["helper.py", "shape.csv"]);
    assert_eq!(job.outputs, ["image.png", "result*.json"]);
    assert_eq!(job.requires, ["numpy", "scipy"]);
    assert_eq!(check::python(source, "fan.py", job)?.python.as_ref(), Some(job));
    assert!(check::python("", "fan.py", &PythonJob::default()).is_err());
    assert!(check::python("", "-c.py", &options).is_err());
    for line in [
        "#RUN in ../x",
        "#RUN in a/b",
        "#RUN in C:x",
        "#RUN in a\\b",
        "#RUN in FAN.py",
        "#RUN in AUX.csv",
        "#RUN in .process.json",
        "#RUN in DATA.csv data.csv",
        "#RUN in *.csv",
        "#RUN in e\u{301}.txt \u{e9}.txt",
        "#RUN out SHAPE.csv",
        "#RUN out ../x",
        "#RUN out [",
        "#RUN requires --upgrade",
        "#RUN in",
        "#RUN pip install",
        "#RUN out runner.log",
    ] {
        assert!(check::python(line, "fan.py", &options).is_err(), "{line}");
    }
    Ok(())
}

#[test]
fn python_needs_one_computer_with_both_the_requested_resources_and_packages() -> Result<()> {
    use crate::operations::python_target;
    use comsolq_shared::queue::Fixed;

    let db = example::database();
    db.execute_batch(
        "INSERT INTO machine (id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES ('mac','Mac','remote','','','macOS','CPU',8,16000,4,12000);",
    )?;
    let mut helper = local(Path::new("jobs"));
    helper.id = "mac".into();
    helper.address = Some("remote".into());
    helper.core_limit = 4;
    helper.memory_limit = 12;
    let mut state = State { machines: vec![local(Path::new("jobs")), helper], ..State::default() };
    let job = PythonJob { environment: "science".into(), requires: vec!["scipy".into()], ..Default::default() };
    let auto = Fixed::default();
    let pin = |id: &str| Fixed { machine: Some(id.into()), ..Fixed::default() };
    python_target(&db, &job, &auto, &state)?;
    python_target(&db, &job, &pin("win"), &state)?;
    assert!(python_target(&db, &job, &pin("unknown"), &state).is_err());
    state.python_environments.insert("win".into(), vec![]);
    assert!(python_target(&db, &job, &pin("win"), &state).unwrap_err().to_string().contains("not registered"));
    python_target(&db, &job, &auto, &state)?;
    let mut env = PythonEnvironment { name: "science".into(), ..Default::default() };
    state.python_environments.insert("win".into(), vec![env.clone()]);
    state.machines[1].online = false;
    assert!(python_target(&db, &job, &auto, &state).unwrap_err().to_string().contains("scipy"));
    state.machines[1].online = true;
    env.packages.insert("scipy".into(), "1".into());
    state.python_environments.insert("mac".into(), vec![env]);
    python_target(&db, &job, &auto, &state)?;
    python_target(&db, &job, &pin("mac"), &state)?;
    assert!(python_target(&db, &job, &pin("win"), &state).is_err());
    for fixed in [Fixed { cores: Some(5), ..Default::default() }, Fixed { memory: Some(13), ..Default::default() }] {
        assert!(python_target(&db, &job, &fixed, &state).unwrap_err().to_string().contains("scipy"));
    }
    Ok(())
}

#[test]
fn python_sweeps_preserve_seed_strings_and_reject_comsol_options() -> Result<()> {
    let mut s = submit(Path::new("fan.py"));
    s.each = vec![("seed_id".into(), vec!["0007".into(), "11".into()])];
    let rows = batch::expand(&s)?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].params[1].1, "0007");
    assert_eq!(rows[1].python.as_deref(), Some(&PythonJob::default()));
    assert!(batch::single("fan.py", &[], None).is_err());
    s.study = Some("std1".into());
    assert!(batch::expand(&s).is_err());
    s.study = None;
    s.change.keep_model = Some(true);
    assert!(batch::expand(&s).is_err());
    s.change.keep_model = None;
    s.files.push("Tip.java".into());
    assert!(batch::expand(&s).is_err());
    s.files.remove(0);
    s.python = Some(Box::default());
    assert!(batch::expand(&s).is_err());
    Ok(())
}

#[test]
#[ignore = "needs a private replay home; run by host regression"]
fn replay_python_reruns_freeze_inputs_and_ignore_the_comsol_version() -> Result<()> {
    let home = required_replay_home()?;
    let temp = tempfile::tempdir_in(home)?;
    let project = temp.path().canonicalize()?;
    let script = project.join("fan.py");
    fs::write(&script, "#RUN in helper.py\n#RUN out result.json\nimport helper\n")?;
    let helper = project.join("helper.py");
    fs::write(&helper, "value = 1")?;
    let jobs = project.join("jobs");
    let mut machine = local(&jobs);
    let mut db = example::database();
    let mut s = submit(&script);
    s.params = vec![("seed_id".into(), "007".into())];
    s.python = Some(Box::new(PythonJob { environment: "science".into(), ..Default::default() }));
    let context = Context { project: project.display().to_string(), ..Context::owner() };
    let request = |s: &Submit| work::Request { context: context.clone(), action: Action::Submit(s.clone()) };
    assert_eq!(perform(&mut db, &machine, &request(&s))?.data["id"], "J3");
    machine.version = "different".into();
    assert_eq!(perform(&mut db, &machine, &request(&s))?.data["duplicates"], json!(["J3"]));
    assert!(measure::Probe::waiting(&db, "J3").is_err());
    s.python.as_mut().unwrap().environment = "other".into();
    assert_eq!(perform(&mut db, &machine, &request(&s))?.data["id"], "J4");
    s.python.as_mut().unwrap().environment = "science".into();
    fs::write(&helper, "value = 2")?;
    assert_eq!(perform(&mut db, &machine, &request(&s))?.data["id"], "J5");
    let again =
        work::Request { context, action: Action::Again { jobs: vec!["J3".into()], change: Default::default() } };
    assert_eq!(perform(&mut db, &machine, &again)?.data["id"], "J6");
    assert_eq!(fs::read_to_string(jobs.join("J6/original/helper.py"))?, "value = 1");
    assert_eq!(fs::read_dir(jobs.join("J6/other"))?.count(), 0);
    assert!(db.query_row(
        "SELECT j.python=k.python AND j.fingerprint=k.fingerprint AND json_extract(j.params,'$.seed_id')='007'
         AND json_extract(j.python,'$.environment')='science' AND i.class='fan.py' AND i.java_io=0
         FROM job j JOIN job k ON k.id=j.again_of JOIN job_input i ON i.job_id=j.id WHERE j.id='J6'",
        [],
        |r| r.get::<_, bool>(0),
    )?);
    Ok(())
}
