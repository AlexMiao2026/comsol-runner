use super::*;
use crate::{
    shared::{database, example},
    submission::tests::{local, perform, submit},
};
use comsolq_shared::{
    experiment::ExperimentSpec,
    python::PythonJob,
    work::{Choice, Context},
};
use serde_json::json;
use std::fs;

#[test]
fn lost_reply_after_commit_keeps_the_same_runs_across_restart() -> Result<()> {
    let home = tempfile::tempdir()?;
    let project = home.path().join("fan-noise");
    fs::create_dir(&project)?;
    let script = project.join("sweep.py");
    let input = project.join("mesh.txt");
    let csv = project.join("plan.csv");
    fs::write(&script, "#RUN in mesh.txt\n#RUN out results.csv\n")?;
    fs::write(&input, "first")?;
    fs::write(&csv, "seed_id\n1\n2\n")?;
    let machine = local(&home.path().join("jobs"));
    let mut db = database::open(home.path())?;
    example::fill(&db);
    let mut s = submit(&script);
    s.runs = Some(csv.display().to_string());
    s.request_id = Some("test-1".into());
    s.again = true;
    s.experiment = Some(Box::new(ExperimentSpec { code: "FN".into(), name: "fan-noise".into(), ..Default::default() }));
    let mut request = Request {
        context: Context { project: project.display().to_string(), dry_run: true, ..Context::owner() },
        action: Action::Submit(s.clone()),
    };
    assert_eq!(perform(&mut db, &machine, &request)?.data["dryRun"], true);
    assert!(!db.prepare("SELECT 1 FROM submission_receipt")?.exists([])?);
    assert!(!db.prepare("SELECT 1 FROM experiment")?.exists([])?);
    request.context.dry_run = false;
    let first = perform(&mut db, &machine, &request)?;
    assert_eq!(first.data["jobs"], json!(["J3.1", "J3.2"]));
    assert_eq!(first.data["requestId"], "test-1");
    assert_eq!(first.data["name"], "sweep");
    let saved: String = db.query_row("SELECT python FROM job WHERE id='J3.1'", [], |r| r.get(0))?;
    let python: PythonJob = serde_json::from_str(&saved)?;
    assert_eq!(python.inputs, ["mesh.txt"]);
    assert_eq!(python.outputs, ["results.csv"]);
    drop(db);

    let mut db = database::open(home.path())?;
    request.context.session = Some("new-session".into());
    assert_eq!(perform(&mut db, &machine, &request)?, first);
    request.context.dry_run = true;
    assert_eq!(perform(&mut db, &machine, &request)?.data["dryRun"], true);
    request.context.dry_run = false;
    for (path, content) in [(&input, "changed"), (&csv, "seed_id\n1\n3\n"), (&script, "#RUN out other.csv\n")] {
        let original = fs::read(path)?;
        fs::write(path, content)?;
        let error = perform(&mut db, &machine, &request).unwrap_err();
        assert!(error.to_string().contains("another --request-id"), "{error}");
        fs::write(path, original)?;
    }
    let mut changed = s.clone();
    changed.change.machine = Some(Choice::Fixed("win".into()));
    request.action = Action::Submit(changed);
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("another --request-id"));
    assert_eq!(crate::experiments::next_round(&db, "FN")?, 2);
    assert_eq!(fs::read_dir(&machine.folder)?.count(), 1);
    request.action = Action::Submit(s);
    request.context.project = home.path().display().to_string();
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J4");
    Ok(())
}

#[test]
fn duplicate_receipt_survives_replacement_and_a_failed_save_leaves_no_jobs() -> Result<()> {
    let home = tempfile::tempdir()?;
    let file = home.path().join("sweep.py");
    fs::write(&file, "#RUN out results.csv\n")?;
    let machine = local(&home.path().join("jobs"));
    let mut db = example::database();
    let mut s = submit(&file);
    s.request_id = Some("original".into());
    let mut request = Request {
        context: Context { project: home.path().display().to_string(), ..Context::owner() },
        action: Action::Submit(s.clone()),
    };
    for key in [String::new(), "a b".into(), "a\nb".into(), "x".repeat(129)] {
        let mut invalid = request.clone();
        let Action::Submit(submit) = &mut invalid.action else { unreachable!() };
        submit.request_id = Some(key);
        assert!(perform(&mut db, &machine, &invalid).unwrap_err().to_string().contains("--request-id"));
    }
    db.execute_batch(
        "CREATE TEMP TRIGGER reject BEFORE INSERT ON submission_receipt
         BEGIN SELECT RAISE(ABORT, 'failed save'); END;",
    )?;
    assert!(perform(&mut db, &machine, &request).unwrap_err().to_string().contains("failed save"));
    assert!(!db.prepare("SELECT 1 FROM job WHERE id='J3'")?.exists([])?);
    assert_eq!(fs::read_dir(&machine.folder)?.count(), 0);
    db.execute_batch("DROP TRIGGER reject")?;
    assert_eq!(perform(&mut db, &machine, &request)?.data["id"], "J3");
    s.request_id = Some("duplicate".into());
    request.action = Action::Submit(s.clone());
    let duplicate = perform(&mut db, &machine, &request)?;
    assert_eq!(duplicate.data["duplicates"], json!(["J3"]));
    db.execute_batch(
        "UPDATE job SET state='running' WHERE id='J3';
         UPDATE job SET state='done', ended_at=100000 WHERE id='J3';",
    )?;
    let mut again = request.clone();
    s.request_id = Some("repeat".into());
    s.again = true;
    again.action = Action::Submit(s);
    let replacement = perform(&mut db, &machine, &again)?;
    assert_eq!(replacement.data["id"], "J4");
    db.execute_batch(
        "UPDATE job SET state='running' WHERE id='J4';
         UPDATE job SET state='done', ended_at=110000 WHERE id='J4';",
    )?;
    assert_eq!(perform(&mut db, &machine, &again)?, replacement);
    assert_eq!(perform(&mut db, &machine, &request)?, duplicate);
    assert_eq!(fs::read_dir(&machine.folder)?.count(), 2);
    Ok(())
}
