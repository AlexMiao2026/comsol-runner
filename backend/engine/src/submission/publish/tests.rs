use super::*;
use crate::shared::example;
use crate::submission::{batch::Project, check::Settings, stage::Script};
use comsolq_shared::{experiment::ExperimentSpec, work::Context};

fn sample() -> Result<Batch> {
    let mut settings = Settings::default();
    settings.kind = "sweep".into();
    let spec = ExperimentSpec { code: "FN".into(), name: "fan-noise".into(), ..Default::default() };
    let runs = ["win", "mac"]
        .into_iter()
        .map(|target| Run {
            script: 0,
            params: "{}".into(),
            setup: "same".into(),
            fingerprint: "same".into(),
            previous: None,
            keep: false,
            experiment: Some((spec.clone(), "same".into())),
            target: Some(target.into()),
        })
        .collect();
    Ok(Batch {
        project: Project::new(&Context::owner(), Some(&spec.name))?,
        machine: "win".into(),
        folder: tempfile::tempdir()?,
        originals: Default::default(),
        scripts: vec![Script { name: "Blade.java".into(), class: "Blade.class".into(), settings, classes: vec![] }],
        runs,
    })
}

#[test]
fn pairs_share_one_transaction_and_match_actual_auto_placements() -> Result<()> {
    let mut db = example::database();
    db.execute_batch(
        "INSERT INTO machine (id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES ('mac','Mac','remote','','','macOS','CPU',8,16000,4,12000);",
    )?;
    let mut batch = sample()?;
    let change = Changes::default();
    let tx = db.transaction()?;
    let (jobs, duplicates) = choose(&tx, &batch, &change, false)?;
    assert!(duplicates.is_empty());
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].experiment_id, jobs[1].experiment_id);
    assert_eq!(jobs[0].fixed.machine.as_deref(), Some("win"));
    assert_eq!(jobs[1].fixed.machine.as_deref(), Some("mac"));
    assert_eq!(experiments::next_round(&tx, "FN")?, 2);
    tx.execute("INSERT INTO submission_source(submission_id,root) VALUES (2,?)", [&batch.project.root])?;
    fs::create_dir_all(batch.folder.path().join("ready/other"))?;
    for (i, job) in jobs.iter().enumerate() {
        fs::create_dir_all(batch.folder.path().join(format!("other/{i}")))?;
        insert(&tx, &batch, job, 2, &format!("J2.{}", i + 4), i + 4, 10 + i as i64)?;
    }
    let mut rerun = sample()?;
    rerun.runs.truncate(1);
    rerun.runs[0].experiment.as_mut().unwrap().0.round = 1;
    rerun.runs[0].target = None;
    assert_eq!(choose(&tx, &rerun, &change, false)?.1, ["J2.4"]);
    let (explicit_repeat, _) = choose(&tx, &rerun, &change, true)?;
    assert!(explicit_repeat[0].supersedes.is_none());
    rerun.runs[0].experiment = None;
    rerun.runs[0].previous = Some("J2.4".into());
    let (again, _) = choose(&tx, &rerun, &change, true)?;
    assert_eq!(again[0].experiment_id, jobs[0].experiment_id);
    assert_eq!(again[0].fixed.machine.as_deref(), Some("win"));
    assert_eq!(again[0].supersedes.as_deref(), Some("J2.4"));
    tx.rollback()?;
    assert_eq!(experiments::next_round(&db, "FN")?, 1);
    for run in &mut batch.runs {
        run.experiment.as_mut().unwrap().0.round = 1;
    }
    let (jobs, _) = choose(&db, &batch, &change, false)?;
    // J2.2 is an Auto job running on Windows, submitted from a different root.
    db.execute("UPDATE job SET experiment_id=? WHERE id='J2.2'", [jobs[0].experiment_id])?;
    assert_eq!(choose(&db, &batch, &change, true)?.1, ["J2.2"]);
    db.execute("UPDATE attempt SET ended_at=99000 WHERE job_id='J2.2'", [])?;
    db.execute("UPDATE job SET state='done',ended_at=99000 WHERE id='J2.2'", [])?;
    let (jobs, duplicates) = choose(&db, &batch, &change, false)?;
    assert_eq!(duplicates, ["J2.2"]);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].fixed.machine.as_deref(), Some("mac"));
    let (again, _) = choose(&db, &batch, &change, true)?;
    assert_eq!(again[0].supersedes.as_deref(), Some("J2.2"));
    let mut data = json!({});
    describe(&db, &[], &duplicates, &mut String::new(), &mut data)?;
    assert_eq!(data["experiments"][0]["displayId"], "FN1.1.1-W");
    db.execute("UPDATE job SET experiment_link=1 WHERE id='J2.2'", [])?;
    assert!(choose(&db, &batch, &change, false)?.1.is_empty());
    batch.runs[0].experiment.as_mut().unwrap().1 = "different".into();
    assert!(choose(&db, &batch, &change, false).is_err());
    Ok(())
}
