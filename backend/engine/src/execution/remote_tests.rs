use super::*;
use crate::settings;
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::transfer::Transfers;
use comsolq_engine::runs::worker::{Sample, remote::Server};
use comsolq_shared::connection::{Connection as Socket, Listener};
use comsolq_shared::settings::Usage;
use serde_json::json;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(15);

fn add_helper(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO machine(id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
         VALUES('lab','Lab','lab','','jobs','Windows','CPU',16,32768,16,24576);
         UPDATE job SET asked_machine='lab' WHERE id='J2.3'")?;
    Ok(())
}

fn register(db: &Connection) -> Result<()> {
    let pin = serde_json::from_value(json!({"id":"a".repeat(32),"folder":"jobs","replay":true}))?;
    crate::bridge::register(db, "lab", &pin, true)
}

fn pair(
    handle: impl Fn(&Peer, &str, Value, &mut Option<Vec<u8>>) -> std::result::Result<Value, String> + Send + Sync + 'static,
) -> Result<(Peer, Peer)> {
    let dir = tempfile::tempdir()?;
    let listener = Listener::bind(dir.path())?;
    let incoming = thread::spawn(move || Peer::accept_blocks(listener.accept().unwrap(), true, handle).unwrap());
    let queue = Peer::accept(Socket::open(dir.path())?, true, |_, _, _| Err("Unexpected reverse call.".into()))?;
    Ok((queue, incoming.join().unwrap()))
}

fn link(workers: &mut Workers, peer: Option<Peer>) -> Result<Link> {
    let link = Link::default();
    link.configure(|test_peer, _| Ok(test_peer.clone()));
    link.set(peer);
    workers.set_links(HashMap::from([("lab".into(), link.clone())]));
    let sample = serde_json::from_value(json!({
        "usage":{"cores":7., "memory":12.},"disk":100.,"total":200.,
        "commit_free_mb":20480,"commit_total_mb":32768,"gpu_used_mb":3000,"gpu_free_mb":4096,
        "gpu_load":{"percent":27.5,"age_ms":1250}
    }))?;
    workers.set_samples(HashMap::from([("lab".into(), sample)]));
    Ok(link)
}

fn state(db: &Connection, computer: &settings::Computer) -> Result<State> {
    let mut machines = settings::read(db, computer)?;
    let lab = machines.iter_mut().find(|m| m.id == "lab").unwrap();
    lab.online = true;
    lab.others = Usage { cores: 7., memory: 12. };
    lab.disk = 100.;
    Ok(State { jobs: crate::queue::read(db)?.jobs, machines, ..State::default() })
}

fn inputs() -> Inputs {
    let mut inputs = Inputs { replay: true, ..Inputs::default() };
    inputs.jobs.entry("J2.3".into()).or_default();
    inputs
}

fn request() -> Start {
    Start { machine: "lab".into(), ..start() }
}

#[test]
fn telemetry_uses_helper_capacity_and_commit_and_clears_stale_samples() -> Result<()> {
    use comsolq_shared::settings::{Pressure, Ram, Utilization};
    let db = checked();
    add_helper(&db)?;
    db.execute("UPDATE machine SET memory_mb=32760,core_limit=8,gpu_name='GPU',gpu_memory_mb=8192 WHERE id='lab'", [])?;
    let computer = settings::Computer::read()?;
    let mut state = state(&db, &computer)?;
    state.now = 21.;
    state.machines[1].last_seen = 20.75;
    let (peer, _other) = pair(|_, _, _, _| Err("No commands expected.".into()))?;
    let mut workers = Workers::default();
    link(&mut workers, Some(peer.clone()))?;
    workers.samples.get_mut("lab").unwrap().commit_free_mb = Some(1024);
    workers.account(&mut state, &mut inputs(), &computer);
    assert_eq!(state.machines[1].cpu_load, Some(Utilization { at_ms: 20_750, percent: 43.75 }));
    assert_eq!(state.machines[1].gpu_load, Some(Utilization { at_ms: 19_500, percent: 27.5 }));
    assert_eq!(
        state.machines[1].ram,
        Some(Ram { at_ms: 20_750, used_mb: 12 * 1024, total_mb: 32_760, pressure: Pressure::Normal })
    );
    assert_eq!(state.machines[1].commit.unwrap().pressure, Pressure::Freeze);
    let sample = workers.samples.get_mut("lab").unwrap();
    sample.commit_free_mb = None;
    sample.commit_total_mb = None;
    state.machines[1].others.memory = 31.5;
    workers.account(&mut state, &mut inputs(), &computer);
    assert_eq!(state.machines[1].ram.unwrap().pressure, Pressure::Stop);
    state.now += 16.;
    workers.account(&mut state, &mut inputs(), &computer);
    assert!(state.machines[1].ram.is_none());
    assert!(state.machines[1].cpu_load.is_none());
    assert!(state.machines[1].gpu_load.is_none());
    peer.close();
    Ok(())
}

#[test]
fn unregistered_offline_stale_and_wrong_mode_cannot_reserve() -> Result<()> {
    let mut db = checked();
    add_helper(&db)?;
    let mut workers = Workers::default();
    let mut state = state(&db, &settings::Computer::read()?)?;
    let start = |workers: &mut Workers, db: &mut Connection, state: &State, inputs: &Inputs| {
        workers.start(db, state, inputs, &request(), |_| panic!("Unexpected worker."))
    };
    assert!(!start(&mut workers, &mut db, &state, &inputs())?);
    let (peer, _other) = pair(|_, _, _, _| Err("No commands expected.".into()))?;
    let link = link(&mut workers, Some(peer.clone()))?;
    assert!(!start(&mut workers, &mut db, &state, &inputs())?);
    register(&db)?;
    assert!(!start(&mut workers, &mut db, &state, &Inputs { replay: false, ..inputs() })?);
    state.machines[1].address = Some("stale".into());
    assert!(!start(&mut workers, &mut db, &state, &inputs())?);
    state.machines[1].address = Some("lab".into());
    link.set(None);
    assert!(!start(&mut workers, &mut db, &state, &inputs())?);
    peer.close();
    assert!(launch::recover(&db)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_preview_uses_verified_helper_limits() -> Result<()> {
    comsolq_engine::runs::command::required_replay_home()?;
    let db = completed_siblings()?;
    add_helper(&db)?;
    register(&db)?;
    db.execute_batch(
        "UPDATE machine SET gpu_name='GPU',gpu_memory_mb=16384 WHERE id='lab';
         UPDATE job SET asked_gpu=1,asked_memory_mb=8192 WHERE id='J2.3'",
    )?;
    let computer = settings::Computer::read()?;
    let mut state = state(&db, &computer)?;
    let mut workers = Workers::default();
    let (peer, _other) = pair(|_, _, _, _| Err("No commands expected.".into()))?;
    link(&mut workers, Some(peer.clone()))?;
    let mut live = inputs();
    let preview = |inputs: &Inputs, state: &State| -> Result<String> {
        let mut data = json!({});
        crate::engine::preview(&db, state, inputs, &mut data, &mut String::new(), &[])?;
        Ok(data["plan"][0]["why"].as_str().unwrap().to_string())
    };
    assert!(preview(&live, &state)?.contains("No matching computer"));
    for (gpu, commit, ram, reason) in [
        (0, 32768, 12., "GPU is unavailable"),
        (16384, 6000, 12., "Ready. Books 8 GB"),
        (16384, 32768, 30., "Hold threshold"),
        (16384, 32768, 12., "Ready. Books 8 GB"),
    ] {
        state.machines[1].others.memory = ram;
        let sample = workers.samples.get_mut("lab").unwrap();
        sample.gpu_free_mb = Some(gpu);
        sample.commit_free_mb = Some(commit);
        workers.account(&mut state, &mut live, &computer);
        let why = preview(&live, &state)?;
        assert!(why.contains(reason), "{why}");
    }
    peer.close();
    Ok(())
}

#[test]
fn replay_cursor_and_measurement_commit_together_and_only_once() -> Result<()> {
    let mut db = completed_siblings()?;
    add_helper(&db)?;
    register(&db)?;
    let run = launch::reserve(&mut db, &request(), "Free.", None, None, Some("lab"))?.unwrap();
    let attempt = run.attempt;
    let mut workers = Workers::default();
    let (controls, _rx) = mpsc::channel();
    workers.active.insert(attempt, Active { controls, keep: false, stop: None, monitor: run.monitor });
    let (saved, confirmations) = mpsc::channel();
    let event = |group: &str, sequence| Notice {
        attempt,
        observed_at: now(),
        cursor: Some(remote::Cursor { group: group.into(), sequence, saved: Some(saved.clone()) }),
        update: Update::Event(Event::Usage(Sample {
            memory_mb: 3100,
            request_mb: Some(8000),
            frozen: true,
            ..Default::default()
        })),
    };
    let before = |db: &Connection| {
        db.query_row("SELECT heard,request_mb FROM attempt WHERE id=?", [attempt], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
        })
    };
    let group = &run.spec.group;
    assert!(matches!(workers.update(&mut db, &event("old", 1))?, Change::None));
    assert!(workers.update(&mut db, &event(group, 2)).is_err());
    db.execute_batch(
        "CREATE TEMP TRIGGER fail BEFORE UPDATE OF request_mb ON attempt BEGIN SELECT raise(ABORT,'test'); END",
    )?;
    let first = event(group, 1);
    assert!(workers.update(&mut db, &first).is_err());
    assert_eq!(before(&db)?, (0, None));
    assert!(workers.active[&attempt].monitor.sample.is_none());
    db.execute_batch("DROP TRIGGER fail")?;
    workers.update(&mut db, &first)?;
    assert!(matches!(workers.update(&mut db, &first)?, Change::None));
    assert_eq!(before(&db)?, (1, Some(8000)));
    assert_eq!(launch::recover(&db)?.pop().unwrap().heard, 1);
    assert_eq!(confirmations.try_iter().count(), 2);
    let batch = [event(group, 2), event(group, 4)];
    assert!(workers.persist(&mut db, &batch).is_err());
    assert_eq!(before(&db)?.0, 1);
    assert_eq!(confirmations.try_iter().count(), 0);
    workers.persist(&mut db, &[event(group, 2), event(group, 3)])?;
    assert_eq!(before(&db)?.0, 3);
    assert_eq!(confirmations.try_iter().count(), 2);
    assert_eq!(db.query_row("SELECT count(*) FROM event WHERE kind='memory'", [], |r| r.get::<_, i64>(0))?, 1);
    Ok(())
}

#[test]
fn helper_commit_memory_and_preemption_stay_on_their_machine() -> Result<()> {
    let mut db = checked();
    add_helper(&db)?;
    register(&db)?;
    let run = launch::reserve(&mut db, &request(), "Free.", None, None, Some("lab"))?.unwrap();
    let mut workers = Workers::default();
    let (peer, _other) = pair(|_, _, _, _| Err("No commands expected.".into()))?;
    link(&mut workers, Some(peer.clone()))?;
    let (controls, remote) = mpsc::channel();
    let mut monitor = run.monitor;
    monitor.sample = Some(Sample { cores: 2., memory_mb: 2048, reserved_mb: Some(3072), ..Default::default() });
    monitor.sample_ms = Some(now());
    workers.active.insert(run.attempt, Active { controls, keep: false, stop: None, monitor });
    let (controls, local) = mpsc::channel();
    let mut monitor = Monitor::default();
    monitor.id = "J2.2".into();
    monitor.machine = "win".into();
    monitor.sample = Some(Sample { cores: 1., memory_mb: 1024, ..Default::default() });
    workers.active.insert(3, Active { controls, keep: false, stop: None, monitor });
    let computer = settings::Computer::read()?;
    let mut state = state(&db, &computer)?;
    let mut inputs = inputs();
    inputs.probes = 1;
    workers.account(&mut state, &mut inputs, &computer);
    assert_eq!(state.machines[0].ours, Usage { cores: 1., memory: 1. });
    assert_eq!(state.machines[1].ours, Usage { cores: 2., memory: 2. });
    assert_eq!(state.machines[1].others, Usage { cores: 5., memory: 10. });
    assert_eq!(inputs.machines["lab"].commit_gb, Some(19.));
    assert_eq!(inputs.machines["lab"].gpu_gb, Some(4.));
    assert!(remote.try_recv().is_err() && local.try_recv().is_err());
    state.machines[0].online = false;
    state.machines[1].others.memory = 31.9;
    workers.account(&mut state, &mut inputs, &computer);
    workers.protect(&mut db, &state)?;
    assert!(remote.try_recv().is_err());
    workers.active.get_mut(&run.attempt).unwrap().monitor.sample.as_mut().unwrap().memory_mb = 8193;
    assert!(workers.protect(&mut db, &state)?);
    assert!(matches!(remote.try_recv(), Ok(Control::Kill)));
    assert!(local.try_recv().is_err());
    peer.close();
    workers.account(&mut state, &mut inputs, &computer);
    assert!(!state.machines[1].online);
    assert_eq!(state.machines[1].ours, Usage::default());
    assert!(state.jobs.iter().find(|j| j.id == "J2.3").unwrap().in_use.is_none());
    assert!(!inputs.machines.contains_key("lab"));
    Ok(())
}

#[test]
fn failures_share_one_budget_across_hosts_and_ignore_duplicate_ends() -> Result<()> {
    let mut db = completed_siblings()?;
    add_helper(&db)?;
    register(&db)?;
    db.execute("UPDATE job SET asked_machine=NULL,retry_limit=2 WHERE id='J2.3'", [])?;
    for (index, (plan, address)) in [(start(), None), (request(), Some("lab")), (start(), None)].into_iter().enumerate()
    {
        let run = launch::reserve(&mut db, &plan, "Free.", None, None, address)?.unwrap();
        let error = if index == 1 { "Out of memory." } else { "Solver stopped." };
        let end = Update::End(End { error: Some(error.into()), ..End::default() });
        events::save(&mut db, run.attempt, &end)?;
        events::save(&mut db, run.attempt, &end)?;
        let job = crate::queue::read(&db)?.jobs.into_iter().find(|j| j.id == "J2.3").unwrap();
        assert_eq!(job.attempts, index as i64 + 1);
        assert_eq!(job.retries_used, (index as u32 + 1).min(2));
        assert_eq!(job.is_waiting(), index < 2);
        assert_eq!(job.is_ended(), index == 2);
        assert_eq!(
            db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, u32>(0))?,
            u32::from(index == 2)
        );
    }
    Ok(())
}

#[test]
fn an_automatic_retry_can_move_to_a_larger_computer() -> Result<()> {
    for fixed in [true, false] {
        let mut db = completed_siblings()?;
        add_helper(&db)?;
        register(&db)?;
        if !fixed {
            db.execute("UPDATE job SET asked_machine=NULL WHERE id='J2.3'", [])?;
        }
        let plan = Start { memory: 20, ..request() };
        let run = launch::reserve(&mut db, &plan, "Free.", None, None, Some("lab"))?.unwrap();
        let end = Update::End(End { error: Some("Out of memory.".into()), ..End::default() });
        events::save(&mut db, run.attempt, &end)?;
        let state = db.query_row("SELECT state FROM job WHERE id='J2.3'", [], |r| r.get::<_, String>(0))?;
        assert_eq!(state, if fixed { "failed" } else { "waiting" });
    }
    Ok(())
}

fn replay_job(tmp: &tempfile::TempDir, source: &[u8]) -> Result<(Connection, std::path::PathBuf)> {
    let folder = tmp.path().join("J2");
    for path in ["original", "other/J2.3", "results", "model", "logs"] {
        fs::create_dir_all(folder.join(path))?;
    }
    fs::write(folder.join("original/Clip.java"), source)?;
    fs::write(folder.join("other/J2.3/Clip.class"), [&[0xca, 0xfe, 0xba, 0xbe][..], source].concat())?;
    let db = completed_siblings()?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
    add_helper(&db)?;
    register(&db)?;
    Ok((db, folder))
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_disconnected_recovery_and_lost_receipt_never_repeat_a_start() -> Result<()> {
    let home = comsolq_engine::runs::command::required_replay_home()?;
    let tmp = tempfile::tempdir_in(home)?;
    let (mut db, folder) = replay_job(&tmp, b"//RUN kind load\n//RUN out force.csv\n")?;
    let transfers = Transfers::default();
    let server = Server::new(tmp.path().join("helper"), Default::default(), transfers.clone())?;
    let (ack, received) = mpsc::channel();
    let connect = |lose: bool| {
        let transfers = transfers.clone();
        let server = server.clone();
        let ack = ack.clone();
        pair(move |peer, method, data, block| {
            if method.starts_with("transfer.") {
                return transfers.handle(method, data, block);
            }
            let result = server.handle(peer, method, data.clone())?;
            if method == "worker.ack" {
                if lose {
                    peer.close()
                }
                ack.send(data).unwrap();
            }
            Ok(result)
        })
    };

    let (peer, _other) = connect(false)?;
    let mut workers = Workers::default();
    let computer = settings::Computer::read()?;
    // This helper starts a real replay process on the test host.
    db.execute("UPDATE machine SET system=? WHERE id='lab'", [settings::probe::description(&computer).system])?;
    let mut state = state(&db, &computer)?;
    let mut inputs = inputs();
    link(&mut workers, Some(peer.clone()))?;
    #[cfg(unix)]
    {
        let sample = workers.samples.get_mut("lab").unwrap();
        sample.commit_free_mb = None;
        sample.commit_total_mb = None;
    }
    workers.account(&mut state, &mut inputs, &computer);
    let starts = comsolq_engine::schedule::plan_with(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].machine, "lab");
    let (tx, rx) = mpsc::channel();
    let send = move |notice| tx.send(notice).is_ok();
    assert!(workers.start(&mut db, &state, &inputs, &starts[0], send.clone())?);
    assert!(!workers.start(&mut db, &state, &inputs, &starts[0], send.clone())?);
    let first = rx.recv_timeout(WAIT)?;
    assert!(matches!(first.update, Update::Event(Event::Started { .. })), "{:?}", first.update);
    workers.update(&mut db, &first)?;
    // Stop the reader with a second record delivered but uncommitted.
    let second = rx.recv_timeout(WAIT)?;
    drop(workers);
    drop(second);
    drop(rx);
    let (tx, rx) = mpsc::channel();
    let send = move |notice| tx.send(notice).is_ok();
    peer.close();
    let run = launch::recover(&db)?.pop().unwrap();
    assert_eq!(run.heard, 1);
    assert!(run.spec.resume.is_some_and(|(pid, _)| pid > 0));

    let mut workers = Workers::default();
    let current = link(&mut workers, None)?;
    workers.recover(&db, send.clone())?;
    workers.recover(&db, send.clone())?;
    assert_eq!(workers.active.len(), 1);
    let key = run.spec.group.split("comsolq-").last().unwrap();
    let copy = tmp.path().join("helper/.remote").join(key).join("J2/results/J2.3/force.csv");
    let result = folder.join("results/J2.3/force.csv");
    fs::write(&result, "keep me")?;
    let (reconnected, _other) = connect(true)?;
    current.set(Some(reconnected));
    let mut seq = 1;
    loop {
        let next = rx.recv_timeout(WAIT)?;
        workers.update(&mut db, &next)?;
        if next.cursor.is_none() {
            assert!(workers.busy(), "{:?}", next.update);
            break;
        }
        seq += 1;
        assert_eq!(next.cursor.as_ref().map(|c| c.sequence), Some(seq), "{:?}", next.update);
        assert!(!matches!(next.update, Update::Event(Event::Started { .. }) | Update::End(_)));
    }
    assert_eq!(fs::read_to_string(&result)?, "keep me");
    assert!(copy.exists());
    workers.acknowledge(&db)?;
    assert!(received.try_recv().is_err());
    let blocked = launch::recover(&db)?.pop().unwrap();
    assert_eq!(blocked.heard, seq);
    assert_eq!(blocked.spec.group, run.spec.group);
    assert!(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM event WHERE kind='warning' AND text LIKE '%force.csv%')",
        [],
        |r| r.get::<_, bool>(0)
    )?);

    // Restart during backoff. A second blocked delivery recovers without another restart.
    drop(workers);
    drop(send);
    assert!(matches!(rx.recv_timeout(WAIT), Err(mpsc::RecvTimeoutError::Disconnected)));
    let mut workers = Workers::default();
    workers.set_links(HashMap::from([("lab".into(), current)]));
    let (tx, rx) = mpsc::channel();
    let send = move |notice| tx.send(notice).is_ok();
    workers.recover(&db, send.clone())?;
    let warning = rx.recv_timeout(WAIT)?;
    assert!(warning.cursor.is_none(), "{:?}", warning.update);
    workers.update(&mut db, &warning)?;
    fs::rename(&result, folder.join("saved.csv"))?;
    let end = rx.recv_timeout(WAIT)?;
    seq += 1;
    assert_eq!(end.cursor.as_ref().map(|c| c.sequence), Some(seq), "{:?}", end.update);
    assert!(matches!(&end.update, Update::End(result) if result.error.is_none()), "{:?}", end.update);
    assert_eq!(fs::read(&result)?, fs::read(&copy)?);
    db.execute_batch("CREATE TEMP TRIGGER refuse BEFORE INSERT ON message BEGIN SELECT raise(ABORT,'test'); END")?;
    assert!(workers.update(&mut db, &end).is_err());
    workers.acknowledge(&db)?;
    assert!(received.try_recv().is_err());
    assert!(copy.exists());
    assert_eq!(launch::recover(&db)?.pop().unwrap().heard, seq - 1);
    db.execute_batch("DROP TRIGGER refuse")?;
    assert!(matches!(workers.update(&mut db, &end)?, Change::Ended));
    workers.acknowledge(&db)?;
    assert_eq!(received.recv_timeout(WAIT)?, json!([key, seq]));
    drop(workers);
    assert!(result.exists() && !copy.exists());
    // The helper removed its copies. The receipt reply never arrived here.
    let mut workers = Workers::default();
    let (again, _other) = connect(false)?;
    link(&mut workers, Some(again.clone()))?;
    workers.recover(&db, send)?;
    workers.acknowledge(&db)?;
    assert_eq!(received.recv_timeout(WAIT)?, json!([key, seq]));
    assert!(!workers.busy());
    assert_eq!(db.query_row("SELECT count(*) FROM attempt WHERE job_id='J2.3'", [], |r| r.get::<_, i64>(0))?, 1);
    assert_eq!(db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, i64>(0))?, 1);
    again.close();
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_refused_stop_keeps_the_same_worker_and_booking() -> Result<()> {
    let tmp = tempfile::tempdir_in(comsolq_engine::runs::command::required_replay_home()?)?;
    let (mut db, _) = replay_job(&tmp, b"//RUN kind sweep\n//RUN out force.csv\n//REPLAY slow\n")?;
    let transfers = Transfers::default();
    let server = Server::new(tmp.path().join("helper"), Default::default(), transfers.clone())?;
    let (peer, _other) = pair(move |peer, method, data, block| {
        if method.starts_with("transfer.") {
            transfers.handle(method, data, block)
        } else {
            server.handle(peer, method, data)
        }
    })?;
    let mut workers = Workers::default();
    link(&mut workers, Some(peer.clone()))?;
    let (tx, rx) = mpsc::channel();
    let computer = settings::Computer::read()?;
    let initial = state(&db, &computer)?;
    let start = Start { gpu: true, ..request() };
    assert!(workers.start(&mut db, &initial, &inputs(), &start, move |notice| tx.send(notice).is_ok())?);
    let first = rx.recv_timeout(WAIT)?;
    assert!(matches!(first.update, Update::Event(Event::Started { .. })), "{:?}", first.update);
    let run = launch::recover(&db)?.pop().unwrap();
    let key = run.spec.group.split("comsolq-").last().unwrap();
    let dir = tmp.path().join("helper/.remote").join(key);
    // The reader is waiting for the first commit. Refuse the next write without closing the link.
    let controls = dir.join("controls.json");
    let saved = dir.join("saved.json");
    fs::rename(&controls, &saved)?;
    fs::create_dir(&controls)?;
    db.execute("UPDATE job SET state='stopping' WHERE id='J2.3'", [])?;
    workers.signal(&db)?;
    workers.update(&mut db, &first)?;
    let mut heard = 1;
    let warning = loop {
        let next = rx.recv_timeout(WAIT)?;
        if next.cursor.is_none() {
            break next;
        }
        workers.update(&mut db, &next)?;
        heard += 1;
    };
    workers.update(&mut db, &warning)?;
    assert!(peer.alive());
    assert!(!fs::read_to_string(dir.join("events.jsonl"))?.contains("\"End\""));
    fs::remove_dir(&controls)?;
    fs::rename(saved, controls)?;
    assert!(workers.busy(), "A refused stop ended a live worker. {:?}", warning.update);
    let pending = launch::recover(&db)?.pop().unwrap();
    assert_eq!(pending.attempt, run.attempt);
    assert_eq!(pending.spec.group, run.spec.group);
    assert_eq!(pending.heard, heard);
    assert_eq!(pending.stop, Some(false));
    assert!(pending.spec.gpu);
    let mut current = state(&db, &computer)?;
    workers.account(&mut current, &mut inputs(), &computer);
    assert!(current.machine("lab").unwrap().gpu_in_use);
    let job = current.jobs.iter().find(|j| j.id == "J2.3").unwrap();
    assert_eq!((job.cores, job.memory), (Some(start.cores), Some(start.memory)));
    assert!(job.warning.contains("stop needs confirmation"), "{}", job.warning);
    assert!(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM event WHERE kind='warning' AND text LIKE '%stop%confirm%')",
        [],
        |r| r.get::<_, bool>(0)
    )?);
    let messages =
        |db: &Connection| db.query_row("SELECT count(*) FROM message WHERE kind='ended'", [], |r| r.get::<_, i64>(0));
    assert_eq!(messages(&db)?, 0);
    while workers.busy() {
        let next = rx.recv_timeout(WAIT)?;
        assert!(!matches!(next.update, Update::Event(Event::Started { .. })));
        if let Update::End(end) = &next.update {
            assert!(end.stopped, "{end:?}");
        }
        workers.update(&mut db, &next)?;
    }
    assert_eq!(messages(&db)?, 1);
    assert_eq!(db.query_row("SELECT count(*) FROM attempt WHERE job_id='J2.3'", [], |r| r.get::<_, i64>(0))?, 1);
    peer.close();
    Ok(())
}

#[test]
fn commit_and_joint_pressure_leave_in_budget_runs_alone() -> Result<()> {
    for joint in [false, true] {
        let mut db = checked();
        add_helper(&db)?;
        register(&db)?;
        let run = launch::reserve(&mut db, &request(), "Free.", None, None, Some("lab"))?.unwrap();
        let (peer, _other) = pair(|_, _, _, _| Err("No commands expected.".into()))?;
        let mut workers = Workers::default();
        link(&mut workers, Some(peer.clone()))?;
        let (controls, receive) = mpsc::channel();
        let mut monitor = run.monitor;
        let sample = Sample { memory_mb: 1434, reserved_mb: Some(6675), ..Default::default() };
        monitor.usage(&mut db, run.attempt, &sample, None, Instant::now())?;
        workers.active.insert(run.attempt, Active { controls, keep: false, stop: None, monitor });
        let computer = settings::Computer::read()?;
        let mut state = state(&db, &computer)?;
        let mut inputs = inputs();
        state.machines[0].online = false;
        if joint {
            state.machines[1].others.memory = 30.75;
        }
        workers.samples.get_mut("lab").unwrap().commit_free_mb = Some(1280);
        workers.account(&mut state, &mut inputs, &computer);
        workers.protect(&mut db, &state)?;
        assert!(receive.try_recv().is_err());
        let frozen = Sample { frozen: true, ..sample.clone() };
        let monitor = &mut workers.active.get_mut(&run.attempt).unwrap().monitor;
        monitor.usage(&mut db, run.attempt, &frozen, None, Instant::now())?;
        workers.samples.get_mut("lab").unwrap().commit_free_mb = Some(20480);
        state.machines[1].others.memory = 12.;
        workers.account(&mut state, &mut inputs, &computer);
        workers.protect(&mut db, &state)?;
        assert!(matches!(receive.try_recv(), Ok(Control::Freeze(false))));
        let monitor = &mut workers.active.get_mut(&run.attempt).unwrap().monitor;
        monitor.usage(&mut db, run.attempt, &sample, None, Instant::now())?;
        let resumed: String =
            db.query_row("SELECT text FROM event WHERE kind='memory' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))?;
        assert!(resumed.contains("Run resumed."), "{resumed}");
        peer.close();
    }
    Ok(())
}
