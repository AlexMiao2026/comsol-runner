use super::*;
use crate::shared::{database, example};

fn spec(task_key: &str, parameter_key: &str) -> ExperimentSpec {
    ExperimentSpec {
        code: "fn".into(),
        name: "fan-noise".into(),
        round: 8,
        task_key: Some(task_key.into()),
        parameter_key: Some(parameter_key.into()),
        ..ExperimentSpec::default()
    }
}

#[test]
fn independent_projects_and_rounds_reuse_keys_in_any_order() -> Result<()> {
    let mut db = database::for_test();
    let tx = db.transaction()?;
    let one = spec("blade", "fine");
    let two = spec("blade", "coarse");
    let three = spec("shaft", "fine");
    let first = resolve(&tx, &one, "a")?;
    let second = resolve(&tx, &two, "b")?;
    let third = resolve(&tx, &three, "c")?;
    assert_eq!(third, resolve(&tx, &three, "c")?);
    assert_eq!(second, resolve(&tx, &ExperimentSpec::parse("FN8.1.2")?, "b")?);
    assert_eq!(first, resolve(&tx, &one, "a")?);
    assert!(resolve(&tx, &one, "other inputs").is_err());
    assert!(resolve(&tx, &ExperimentSpec { task: Some(2), ..one.clone() }, "a").is_err());
    assert!(resolve(&tx, &ExperimentSpec { parameter_set: Some(2), ..one.clone() }, "a").is_err());
    assert!(resolve(&tx, &ExperimentSpec { task: Some(1), ..spec("other", "fine") }, "a").is_err());
    assert!(resolve(&tx, &ExperimentSpec { parameter_set: Some(1), ..spec("blade", "other") }, "a").is_err());
    assert_eq!(next_round(&tx, "FN")?, 9);
    assert_eq!(next_round(&tx, "sc")?, 1);
    let next = resolve(&tx, &ExperimentSpec { round: 0, ..one }, "d")?;
    register(&tx, "sc", "snap-clip")?;
    assert!(register(&tx, "SC", "fan-noise").is_err());
    assert!(register(&tx, "FAN", "Fan-Noise").is_err());
    let other = resolve(&tx, &ExperimentSpec { code: "SC".into(), round: 8, ..Default::default() }, "e")?;
    let address = |id| {
        tx.query_row("SELECT round,task,parameter_set FROM experiment WHERE id=?", [id], |r| {
            Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?, r.get::<_, u32>(2)?))
        })
    };
    assert_eq!(address(first)?, (8, 1, 1));
    assert_eq!(address(second)?, (8, 1, 2));
    assert_eq!(address(third)?, (8, 2, 1));
    assert_eq!(address(next)?, (9, 1, 1));
    assert_eq!(address(other)?, (8, 1, 1));
    tx.rollback()?;
    assert_eq!(next_round(&db, "fn")?, 1);
    assert!(resolve(&db, &ExperimentSpec::parse("FN8.1.1")?, "a").is_err());
    Ok(())
}

#[test]
fn competing_writers_reuse_one_number_and_allocate_the_next_set() -> Result<()> {
    use rusqlite::TransactionBehavior;
    use std::{sync::mpsc, thread, time::Duration};

    let home = tempfile::tempdir()?;
    let mut db = database::open(home.path())?;
    let mut other = database::open(home.path())?;
    other.busy_timeout(Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let first = resolve(&tx, &spec("blade", "fine"), "a")?;
    let (start, ready) = mpsc::channel();
    let writer = thread::spawn(move || {
        start.send(()).unwrap();
        let tx = other.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        let same = resolve(&tx, &spec("blade", "fine"), "a").unwrap();
        let second = resolve(&tx, &spec("blade", "coarse"), "b").unwrap();
        tx.commit().unwrap();
        (same, second)
    });
    ready.recv_timeout(Duration::from_secs(5))?;
    tx.commit()?;
    let (same, second) = writer.join().unwrap();
    assert_eq!(first, same);
    assert_eq!(second, resolve(&db, &ExperimentSpec::parse("FN8.1.2")?, "b")?);
    assert_eq!(db.query_row("SELECT count(*) FROM experiment", [], |r| r.get::<_, u32>(0))?, 2);
    Ok(())
}

#[test]
fn actual_machine_is_saved_once_per_attempt_and_retargeting_checks_scope() -> Result<()> {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO machine(id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES ('remote','Mac','remote','/app','/jobs','macOS','chip',2,8000,2,7000),
                ('other','Other','other','/app','/jobs','Windows 11','chip',2,8000,2,7000);",
    )?;
    assert_eq!(db.query_row("SELECT code FROM machine WHERE id='other'", [], |r| r.get::<_, String>(0))?, "W2");
    assert!(set_machine(&db, "remote", "W2").is_err());
    let id = resolve(&db, &spec("blade", "fine"), "a")?;
    db.execute("UPDATE job SET experiment_id=?,asked_machine='win' WHERE id='J2.1'", [id])?;
    db.execute("UPDATE job SET experiment_id=?,asked_machine='remote',fingerprint='f2' WHERE id='J2.3'", [id])?;
    assert!(db.execute("UPDATE job SET asked_machine='win' WHERE id='J2.3'", []).is_err());
    assert_eq!(current(&db, "J2.3")?.unwrap().display_id, "FN8.1.1");
    db.execute_batch(
        "INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at)
         VALUES ('J2.3',1,'remote','free',1,2000,'test',0,100000);
         UPDATE job SET state='running' WHERE id='J2.3';",
    )?;
    set_machine(&db, "remote", "ma2")?;
    assert_eq!(current(&db, "J2.3")?.unwrap().display_id, "FN8.1.1-M");
    assert!(set_machine(&db, "other", "M").is_err());
    db.execute_batch(
        "UPDATE attempt SET ended_at=110000,requeued_why='out of memory' WHERE job_id='J2.3';
         UPDATE job SET state='waiting',asked_machine=NULL WHERE id='J2.3';",
    )?;
    assert_eq!(current(&db, "J2.3")?.unwrap().display_id, "FN8.1.1");
    db.execute_batch(
        "INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,started_at)
         VALUES ('J2.3',2,'other','free',1,3000,'test',0,120000);
         UPDATE job SET state='running' WHERE id='J2.3';",
    )?;
    assert_eq!(current(&db, "J2.3")?.unwrap().display_id, "FN8.1.1-W2");
    assert_eq!(read(&db, "J2.3", Some("remote"))?.unwrap().display_id, "FN8.1.1-M");
    assert!(current(&db, "J1")?.is_none());
    Ok(())
}
