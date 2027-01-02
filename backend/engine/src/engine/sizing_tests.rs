use super::*;
use crate::engine::{Finished, Order};
use crate::shared::example;
use crate::{settings::Computer, submission};
use comsolq_engine::runs::command::required_replay_home;
use comsolq_shared::work::{Action, Context, Measure, Request, Submit, Tell};
use std::{fs, sync::mpsc::channel, time::Duration};

#[test]
fn a_probe_needs_spare_capacity_even_before_a_solve_sends_its_first_sample() -> Result<()> {
    let mut engine = Engine::load(example::database(), Computer::read()?)?;
    assert!(engine.sizing.candidates.is_empty());
    let machine = &mut engine.state.machines[0];
    machine.others = Default::default();
    machine.disk = 100.;
    // Use the fixture's pressure as well as its capacity, independent of other work on this host.
    machine.commit = Some(comsolq_shared::settings::Commit {
        at_ms: 0,
        free_mb: 3000,
        limit_mb: 40000,
        pressure: comsolq_shared::settings::Pressure::Hold,
    });
    // The example has one running solve with eight cores and 10 GB booked.
    machine.core_limit = 10;
    machine.memory_limit = 14;
    engine.inputs.machines.clear();
    assert!(!engine.room_for_probe());
    engine.state.machines[0].commit = None;
    assert!(engine.room_for_probe());
    engine.state.machines[0].core_limit = 9;
    assert!(!engine.room_for_probe());
    engine.state.machines[0].core_limit = 10;
    engine.state.machines[0].memory_limit = 13;
    assert!(!engine.room_for_probe());
    engine.state.machines[0].memory_limit = 14;
    let limits = engine.inputs.machines.entry("win".into()).or_default();
    limits.commit_gb = Some(13.);
    assert!(!engine.room_for_probe());
    engine.inputs.machines.clear();
    engine.state.paused = true;
    assert!(!engine.room_for_probe());
    engine.state.paused = false;
    engine.state.machines[0].paused = true;
    assert!(!engine.room_for_probe());
    engine.state.machines[0].paused = false;
    engine.inputs.probes = 1;
    assert!(!engine.room_for_probe());
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_measures_only_the_two_ends_and_reuses_them() -> Result<()> {
    let home = required_replay_home()?;
    let temp = tempfile::tempdir_in(home)?;
    let file = temp.path().join("TipSweep.java");
    fs::write(&file, include_str!("../../../../docs/agents/TipSweep.java"))?;
    let db = example::database();
    db.execute_batch(
        "DELETE FROM submission;
        UPDATE machine SET cores=1000, memory_mb=1024000, core_limit=4, memory_limit_mb=16384, disk_keep_mb=0",
    )?;
    db.execute("UPDATE machine SET job_folder=?", [temp.path().join("jobs").to_str()])?;
    // This replay exercises two concurrent probes regardless of unrelated work on the test host.
    let mut computer = Computer::read()?;
    computer.commit_mb = Some((16 * 1024, 32 * 1024));
    let mut engine = Engine::load(db, computer)?;
    let machine = &engine.state.machines[0];
    let context = Context { project: temp.path().display().to_string(), ..Context::owner() };
    let request = Request {
        context: context.clone(),
        action: Action::Submit(Submit {
            experiment: None,
            python: None,
            request_id: None,
            files: vec![file.display().to_string()],
            params: vec![],
            each: vec![("length".into(), vec!["10[mm]".into(), "20[mm]".into(), "30[mm]".into()])],
            runs: None,
            name: None,
            project: None,
            study: None,
            tell: Tell::End,
            again: false,
            change: Default::default(),
        }),
    };
    let prepared = submission::prepare(submission::resolve(&engine.db, &request)?, machine)?;
    let by = history::By { who: "owner", command: None };
    submission::commit(&mut engine.db, by, &request, prepared, &engine.state, &engine.inputs)?;
    engine.db.execute_batch("UPDATE job SET asked_cores=8; INSERT INTO setting VALUES('queue_paused_by','owner')")?;
    engine.changed.jobs = true;
    let (send, receive) = channel();
    let pool = Pool::new(send);
    let finish = |engine: &mut Engine| -> Result<()> {
        let Order::Finished(order) = receive.recv_timeout(Duration::from_secs(10))? else { panic!("no worker reply") };
        let Finished::Size(outcome) = *order else { panic!("expected a size reading") };
        engine.sized(*outcome, &pool)?;
        engine.refresh()
    };
    engine.refresh()?;
    engine.measure_waiting(&pool)?;
    assert_eq!(engine.inputs.probes, 0);
    engine.db.execute("DELETE FROM setting WHERE name='queue_paused_by'", [])?;
    engine.changed.pause = true;
    engine.refresh()?;
    engine.measure_waiting(&pool)?;
    assert_eq!(engine.inputs.probes, 2);
    assert_eq!(engine.sizing.active.len(), 2);
    assert!(!engine.room_for_probe());
    assert!(engine.inputs.jobs["J3.1"].measuring && engine.inputs.jobs["J3.3"].measuring);
    assert!(!engine.inputs.jobs["J3.2"].measuring);
    let mut data = serde_json::json!({});
    planning::preview(&engine.db, &engine.state, &engine.inputs, &mut data, &mut String::new(), &[])?;
    assert!(data["plan"][0]["why"].as_str().unwrap().contains("Being measured"));
    // A runnable solve takes priority, but probes hold their reservations until exit.
    // Keep it within the probes' combined booking to avoid depending on the host's free Windows commit.
    engine.db.execute("UPDATE job SET asked_cores=4, asked_memory_mb=8192 WHERE run=1", [])?;
    engine.changed.jobs = true;
    engine.refresh()?;
    assert!(engine.sizing.active.values().all(|a| a.control.cancelled()));
    assert!(engine.decisions.starts.is_empty());
    finish(&mut engine)?;
    finish(&mut engine)?;
    assert_eq!(engine.decisions.starts[0].id, "J3.1");
    engine.measure_waiting(&pool)?;
    assert!(engine.sizing.active.is_empty());
    engine.db.execute("UPDATE job SET asked_cores=8", [])?;
    engine.changed.jobs = true;
    engine.refresh()?;
    engine.measure_waiting(&pool)?;
    finish(&mut engine)?;
    finish(&mut engine)?;
    assert!(engine.sizing.failed.is_empty());
    assert_eq!(engine.inputs.probes, 0);
    engine.measure_waiting(&pool)?;
    assert!(engine.sizing.active.is_empty());
    let values = engine
        .db
        .prepare("SELECT unknowns FROM job ORDER BY run")?
        .query_map([], |r| r.get::<_, Option<i64>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(values, [Some(3402), None, Some(3402)]);
    assert_eq!(engine.db.query_row("SELECT count(*) FROM attempt", [], |r| r.get::<_, i32>(0))?, 0);
    assert_eq!(engine.db.query_row("SELECT count(*) FROM mesh", [], |r| r.get::<_, i32>(0))?, 2);
    engine.db.execute("UPDATE job SET unknowns=500000 WHERE run=3", [])?;
    let inputs = planning::inputs(&engine.db)?;
    assert_eq!(inputs.jobs["J3.2"].cpu.gb, inputs.jobs["J3.3"].cpu.gb);
    assert!(inputs.jobs["J3.2"].cpu.gb > engine.inputs.jobs["J3.2"].cpu.gb);

    let ask = |engine: &mut Engine, length: &str| -> Result<_> {
        let mut request = Box::new(Request {
            context: context.clone(),
            action: Action::Measure(Measure::File {
                file: file.display().to_string(),
                params: vec![("length".into(), length.into())],
                study: None,
            }),
        });
        let (answer, reply) = channel();
        let intake = crate::gateway::capture_work(&mut request)?;
        engine.prepare(&pool, Submission { request, who: "owner".into(), command: None, answer }, intake)?;
        finish(engine)?;
        Ok(reply)
    };
    let Answer::Report(cached) = ask(&mut engine, "10[mm]")?.try_recv()? else { panic!("no cache") };
    assert_eq!(cached.data["measurement"], "history");
    let reply = ask(&mut engine, "20[mm]")?;
    assert_eq!(engine.inputs.probes, 1);
    assert!(engine.inputs.jobs["J3.2"].measuring);
    finish(&mut engine)?;
    let Answer::Report(measured) = reply.try_recv()? else { panic!("no fresh reading") };
    assert_eq!(measured.data["measurement"], "mesh");
    assert_eq!(engine.inputs.probes, 0);
    // A missing class keeps its conservative booking and cannot trigger a probe on every pulse.
    engine.db.execute("DELETE FROM mesh WHERE fingerprint=(SELECT fingerprint FROM job WHERE run=3)", [])?;
    engine.db.execute("UPDATE job SET unknowns=NULL WHERE run=3", [])?;
    let class = temp.path().join("jobs/J3/other/J3.3/TipSweep.class");
    fs::remove_file(class)?;
    engine.changed.jobs = true;
    engine.refresh()?;
    engine.measure_waiting(&pool)?;
    finish(&mut engine)?;
    assert!(engine.sizing.failed.contains("J3.3"));
    engine.measure_waiting(&pool)?;
    assert!(engine.sizing.active.is_empty());
    assert!(engine.state.jobs[2].why.contains("Mesh size unavailable"));
    drop(engine);
    temp.close()?;
    Ok(())
}
