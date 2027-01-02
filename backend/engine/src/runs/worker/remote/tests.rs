use super::*;
use crate::relay::Peer;
use crate::runs::transfer::Transfers;
use crate::runs::worker::{self, Artifact, tests::fixture};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::Duration;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn job(dir: &Path, batch: bool, scenario: &str) -> Result<Spec> {
    let mut spec = fixture(dir, batch, scenario)?;
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    spec.group = format!(r"Local\comsolq-{:032X}", u128::from_ne_bytes(bytes));
    Ok(spec)
}

pub(super) fn python_job(dir: &Path) -> Result<Spec> {
    let mut spec = job(dir, true, "")?;
    spec.script = "fan-noise.py".into();
    spec.class.clone_from(&spec.script);
    spec.gpu_able = false;
    spec.patterns = vec!["*.csv".into(), "data.npz".into()];
    spec.python = Some(comsolq_shared::python::PythonJob {
        inputs: vec!["input.csv".into()],
        outputs: spec.patterns.clone(),
        ..Default::default()
    });
    fs::write(spec.folder.join("original").join(&spec.script), "print('ready')")?;
    spec.python_originals = crate::runs::transfer::manifest(
        &spec.folder,
        vec![format!("original/{}", spec.script), "original/input.csv".into()],
    )?;
    Ok(spec)
}

#[test]
fn changed_python_originals_cannot_run_locally_or_become_a_new_upload() -> Result {
    for name in ["fan-noise.py", "input.csv"] {
        let root = tempfile::tempdir_in(command::replay_home()?.unwrap_or_else(std::env::temp_dir))?;
        let mut spec = python_job(root.path())?;
        let order = Order::from_spec(&spec)?;
        let helper = order.local(root.path(), Path::new(""))?;
        assert_eq!(helper.python_originals, spec.python_originals);
        let file = spec.folder.join("original").join(name);
        let mut data = fs::read(&file)?;
        data[0] ^= 1;
        fs::write(file, data)?;
        assert!(matches!(Order::from_spec(&spec), Err(e) if e.to_string().contains("checksum")));
        fs::create_dir(&spec.work)?;
        assert!(spec.inputs().unwrap_err().to_string().contains("checksum"));
        spec.resume = Some((12, 345));
        assert_eq!(Order::from_spec(&spec)?.inputs, order.inputs);
    }
    Ok(())
}

#[test]
fn a_reserved_python_result_or_extra_leaves_a_deliverable_failure_and_logs() -> Result {
    for declared in [true, false] {
        let root = tempfile::tempdir()?;
        let mut spec = python_job(root.path())?;
        if declared {
            spec.patterns = vec!["*.json".into()];
            spec.python.as_mut().unwrap().outputs.clone_from(&spec.patterns);
        }
        spec.validate()?;
        fs::create_dir(&spec.work)?;
        let inputs = spec.inputs()?;
        fs::write(spec.work.join("job.json"), "keep this")?;
        fs::write(spec.work.join("data.npz"), "keep this too")?;
        fs::write(spec.work.join("labels.csv"), "ok")?;
        fs::write(spec.work.join(command::SCRIPT_LOG), "ready")?;
        let mut end = End { exit: Some(0), ..End::default() };
        let (_tx, rx) = channel();
        worker::collect::finish(&spec, &inputs, &mut end, &mut worker::Requests::default(), &rx)?;
        assert!(end.error.as_deref().unwrap().contains("Cannot transfer"));
        let manifest = files::outputs(&spec, &end)?;
        assert!(manifest.iter().all(|file| file.path.starts_with("logs/")));
        assert!(manifest.iter().any(|file| file.path.ends_with("script.log")));
        crate::runs::transfer::verify(&spec.folder, &manifest)?;
        assert_eq!(fs::read_to_string(spec.work.join("job.json"))?, "keep this");
        assert_eq!(fs::read_to_string(spec.work.join("data.npz"))?, "keep this too");
        assert!(fs::read_to_string(spec.category("logs").join(paths::RUNNER))?.contains("Cannot transfer"));
    }
    Ok(())
}

#[test]
fn python_stages_only_declared_inputs_and_checks_new_results_and_logs() -> Result {
    let root = tempfile::tempdir_in(command::replay_home()?.unwrap_or_else(std::env::temp_dir))?;
    let spec = python_job(root.path())?;
    let mut order = Order::from_spec(&spec)?;
    assert_eq!(order.inputs.len(), 2);
    assert!(order.inputs.iter().all(|file| file.path.starts_with("original/")));
    let local = |order: &Order| order.local(root.path(), Path::new(""));
    assert_eq!(local(&order)?.python, spec.python);
    order.class = "Tip.class".into();
    assert!(local(&order).is_err());
    order.class.clone_from(&spec.script);
    order.inputs.pop();
    assert!(local(&order).is_err());

    fs::create_dir(&spec.work)?;
    let inputs = spec.inputs()?;
    assert!(!spec.work.join("Tip.class").exists());
    assert!(!spec.work.join("Tip.java").exists());
    fs::write(spec.work.join("input.csv"), "modified")?;
    fs::write(spec.work.join("labels.csv"), "low,high")?;
    fs::write(spec.work.join("data.npz"), [0, 1, 2])?;
    fs::write(spec.work.join("extra.txt"), "extra")?;
    fs::write(spec.work.join(command::SCRIPT_LOG), "ready")?;
    let mut end = End { exit: Some(0), ..End::default() };
    let (_tx, rx) = channel();
    worker::collect::finish(&spec, &inputs, &mut end, &mut worker::Requests::default(), &rx)?;
    assert!(end.error.is_none(), "{end:?}");
    assert_eq!(end.files.iter().filter(|f| f.category == "results").count(), 2);
    assert_eq!(fs::read(spec.category("results").join("data.npz"))?, [0, 1, 2]);
    assert_eq!(fs::read_to_string(spec.folder.join("original").join("input.csv"))?, "999");
    assert_eq!(fs::read_to_string(spec.category("logs").join(command::SCRIPT_LOG))?, "ready");
    assert!(fs::read_to_string(spec.category("logs").join(paths::RUNNER))?.contains("Python exit code: 0"));
    crate::runs::transfer::verify(&spec.folder, &files::outputs(&spec, &end)?)?;
    Ok(())
}

#[test]
fn python_inputs_cannot_satisfy_a_pattern_and_empty_outputs_fail() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = python_job(root.path())?;
    for bad in ["INPUT.csv", "runner.log", "../outside", "dir/mod.py"] {
        spec.python.as_mut().unwrap().inputs.push(bad.into());
        assert!(spec.python_inputs().is_err(), "{bad}");
        spec.python.as_mut().unwrap().inputs.pop();
    }
    spec.validate()?;
    fs::create_dir(&spec.work)?;
    let inputs = spec.inputs()?;
    fs::write(spec.work.join("data.npz"), [])?;
    let (_tx, rx) = channel();
    let mut end = End::default();
    worker::collect::finish(&spec, &inputs, &mut end, &mut worker::Requests::default(), &rx)?;
    assert!(end.error.is_some());
    assert!(end.files.iter().any(|f| f.problem.as_deref() == Some("*.csv was not written.")));
    assert!(end.files.iter().any(|f| f.problem.as_deref() == Some("data.npz is empty.")));
    Ok(())
}

fn pair(server: Server, transfers: Transfers, conflict: Option<PathBuf>) -> (Peer, Peer) {
    let conflict = std::sync::Mutex::new(conflict);
    Peer::pair_blocks(
        |_, _, _| Err("Unexpected reverse call.".into()),
        move |peer, method, data, block| {
            // Race creation of the private download folder once, before the first block.
            if method == "transfer.open"
                && let Some(path) = conflict.lock().unwrap().take()
            {
                fs::write(path, "keep me").unwrap();
            }
            if method.starts_with("transfer.") {
                transfers.handle(method, data, block)
            } else {
                server.handle(peer, method, data)
            }
        },
    )
}

#[test]
fn portable_names_cannot_escape_or_switch_jobs() -> Result {
    let tmp = tempfile::tempdir()?;
    let spec = job(tmp.path(), true, "")?;
    let mut order = Order {
        key: token(&spec.group)?.into(),
        replay: false,
        id: spec.id.clone(),
        display_id: None,
        number: 1,
        class: spec.class.clone(),
        script: spec.script.clone(),
        python: None,
        kind: spec.kind.clone(),
        study: None,
        params: vec![],
        patterns: spec.patterns.clone(),
        cores: 1,
        gpu: false,
        gpu_able: false,
        java_io: false,
        inputs: files::inputs(&spec)?,
    };
    let local = |order: &Order| order.local(tmp.path(), Path::new("approved"));
    assert_eq!(local(&order)?.comsol, Path::new("approved"));
    assert_eq!(token(&local(&order)?.group)?, token(&spec.group)?);
    assert!(json!(order).get("display_id").is_none());
    order.display_id = Some("FN8.1.1-M".into());
    let restored = serde_json::from_value::<Order>(json!(order))?;
    assert_eq!(local(&restored)?.display_id.as_deref(), Some("FN8.1.1-M"));
    assert_eq!(local(&restored)?.id, spec.id);
    order.display_id = Some("invalid\nlabel".into());
    assert!(local(&order).is_err());
    order.display_id = None;
    let mut value = json!(order);
    value["folder"] = json!("../elsewhere");
    assert!(serde_json::from_value::<Order>(value).is_err());
    order.id = "J2.3/../J1".into();
    assert!(local(&order).is_err());
    order.id = "J2.4".into();
    assert!(local(&order).is_err());
    order.id = spec.id.clone();
    order.inputs[0].path = "original/batch.log".into();
    assert!(local(&order).is_err());
    for (category, path) in [("original", "Tip.java"), ("other", "attempt-2/a"), ("results", "../bad")] {
        let file = Artifact {
            category: category.into(),
            path: spec.relative(path),
            bytes: 0,
            sha256: Some("0".repeat(64)),
            problem: None,
        };
        assert!(files::outputs(&spec, &End { files: vec![file], ..End::default() }).is_err());
    }
    Ok(())
}

#[test]
fn a_recovered_monitor_cannot_replace_the_saved_process() -> Result {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let mut journal = journal::Journal::open(&root)?;
    let start = |created| Update::Event(Event::Started { pid: 12, created });
    journal.append(start(100))?;
    journal.append(start(100))?;
    assert!(journal.append(start(101)).is_err());
    assert_eq!(journal.count(), 1);
    drop(journal);
    let mut file = fs::OpenOptions::new().append(true).open(root.join("events.jsonl"))?;
    let conflict = Record { sequence: 2, at_ms: 102, update: start(101) };
    writeln!(file, "{}", serde_json::to_string(&conflict)?)?;
    drop(file);
    assert!(journal::Journal::open(&root).is_err());
    Ok(())
}

#[test]
fn a_partial_line_is_never_offered_twice() -> Result {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let mut journal = journal::Journal::open(&root)?;
    journal.append(Update::Event(Event::Collecting))?;
    drop(journal);
    fs::OpenOptions::new().append(true).open(root.join("events.jsonl"))?.write_all(b"{\"sequence\":2")?;
    let mut journal = journal::Journal::open(&root)?;
    assert_eq!(journal.count(), 1);
    journal.append(Update::End(End::default()))?;
    assert!(journal.read(3).is_err());
    drop(journal);
    let mut journal = journal::Journal::open(&root)?;
    assert!(journal.finished);
    assert_eq!(journal.read(1)?.len(), 1);
    assert_eq!(journal.read(0)?[1].sequence, 2);
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_reconnect_after_start_and_repeat_receipt() -> Result {
    let home = command::required_replay_home()?;
    let tmp = tempfile::tempdir_in(home)?;
    let helper = tmp.path().join("helper");
    let mut spec = job(tmp.path(), true, "")?;
    spec.keep_model = true;
    spec.display_id = Some("FN8.1.1-M".into());
    spec.number = 2;
    spec.work = spec.category("other").join("attempt-2");
    spec.validate()?;
    fs::write(spec.category("logs").join("runner.log"), "Earlier attempt")?;
    let transfers = Transfers::default();
    let server = Server::new(helper.clone(), PathBuf::new(), transfers.clone())?;
    assert!(Server::new(helper.clone(), PathBuf::new(), Transfers::default()).is_err());
    let link = Link::default();
    link.configure(|test_peer, _| Ok(test_peer.clone()));
    let conflict = spec.category("other").join(format!(".download-{}", token(&spec.group)?));
    let (next, _other) = pair(server.clone(), transfers.clone(), Some(conflict.clone()));
    let mut invalid = Order::from_spec(&spec)?;
    invalid.replay = false;
    assert!(next.call("worker.prepare", json!([invalid, false, null]), Duration::from_secs(2)).is_err());
    let current = link.clone();
    let replace = next.clone();
    let (first, _old) = Peer::pair_blocks(
        |_, _, _| Err("No reverse calls.".into()),
        move |peer, method, data, block| {
            if method.starts_with("transfer.") {
                return transfers.handle(method, data, block);
            }
            let answer = server.handle(peer, method, data)?;
            if method == "worker.read" {
                // The child is authorized, but the reply never reaches its queue.
                current.set(Some(replace.clone()));
                peer.close();
            }
            Ok(answer)
        },
    );
    link.set(Some(first));
    let mut records = Vec::new();
    let (_tx, rx) = channel();
    run(
        &link,
        spec.clone(),
        rx,
        0,
        Activity::default(),
        |issue| {
            let Update::DeliveryBlocked(error) = issue else { panic!("{issue:?}") };
            assert!(error.contains("already exists"), "{error}");
            fs::rename(&conflict, tmp.path().join("saved")).unwrap();
            true
        },
        |record, _| {
            assert_eq!(record.sequence, records.len() as u64 + 1);
            assert!(record.at_ms > 0);
            records.push(record);
            true
        },
    )?;
    assert_eq!(fs::read_to_string(tmp.path().join("saved"))?, "keep me");
    assert_eq!(
        records.iter().filter(|r| matches!(r.update, Update::Event(Event::Started { .. }))).count(),
        1,
        "{records:?}"
    );
    let last = records.last().unwrap();
    let Update::End(ref end) = last.update else { panic!("Missing terminal record") };
    assert!(end.error.is_none(), "{end:?}");
    let result = spec.category("results").join("tip.csv");
    let copy =
        helper.join(".remote").join(token(&spec.group)?).join("J2").join("results").join(&spec.id).join("tip.csv");
    assert_eq!(fs::read(&result)?, fs::read(&copy)?);
    assert!(spec.category("model").join("Tip-result_store.mph").is_file());
    assert!(spec.category("logs").join("usage.csv").is_file());
    assert_eq!(fs::read_to_string(spec.category("logs").join("runner-1.log"))?, "Earlier attempt");
    assert!(
        fs::read_to_string(spec.category("logs").join("runner.log"))?.starts_with("[FN8.1.1-M] [J2.3] [Attempt 2]")
    );
    assert!(ack(&next, &spec.group, last.sequence - 1).is_err());
    assert!(copy.is_file());
    // The queue published its files but restarted before committing the end.
    let (_tx, rx) = channel();
    let mut repeated = 0;
    let recovered = Activity::default();
    run(
        &link,
        spec.clone(),
        rx,
        last.sequence - 1,
        recovered.clone(),
        |e| panic!("{e:?}"),
        |record, _| {
            let Update::End(end) = record.update else { panic!("Repeated a committed event") };
            assert!(end.files.iter().any(|f| f.path == spec.relative("runner-1.log")));
            repeated += 1;
            true
        },
    )?;
    assert_eq!(repeated, 1);
    let archived = super::super::log_lines(&spec.category("logs"), 20)?;
    assert!(!archived.is_empty());
    assert_eq!(recovered.logs.lines(20), archived);
    let bytes = fs::read(&copy)?;
    fs::write(&copy, "changed")?;
    assert!(ack(&next, &spec.group, last.sequence).is_err());
    assert_eq!(fs::read_to_string(&copy)?, "changed");
    fs::write(&copy, bytes)?;
    ack(&next, &spec.group, last.sequence)?;
    ack(&next, &spec.group, last.sequence)?;
    assert!(!copy.exists());
    assert!(result.is_file());
    assert!(
        next.call("worker.prepare", json!([Order::from_spec(&spec)?, false, null]), Duration::from_secs(2)).is_err()
    );
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_helper_restart_finds_the_same_process_and_stops_it() -> Result {
    let home = command::required_replay_home()?;
    let tmp = tempfile::tempdir_in(home)?;
    let helper = tmp.path().join("helper");
    let mut spec = job(tmp.path(), false, "slow")?;
    let order = Order::from_spec(&spec)?;
    let dir = helper.join(".remote").join(&order.key);
    fs::create_dir_all(&dir)?;
    let original = job(&dir, false, "slow")?;
    let local = order.local(&dir, Path::new(""))?;
    assert_eq!(local.folder, original.folder);
    fs::write(dir.join("order.json"), serde_json::to_vec(&order)?)?;
    let controls = json!({"serial": 1, "requests": worker::Requests::default()});
    fs::write(dir.join("controls.json"), serde_json::to_vec(&controls)?)?;
    let mut journal = journal::Journal::open(&dir)?;
    let (_tx, rx) = channel();
    let detached = worker::run_checked(local, rx, |event| {
        journal.append(Update::Event(event)).unwrap();
        false
    });
    assert!(detached.is_err());
    spec.resume = Some(journal.identity.unwrap());
    drop(journal);
    let transfers = Transfers::default();
    let server = Server::new(helper, PathBuf::new(), transfers.clone())?;
    let (peer, _other) = pair(server, transfers, None);
    let link = Link::default();
    link.configure(|test_peer, _| Ok(test_peer.clone()));
    link.set(Some(peer.clone()));
    let (tx, rx) = channel();
    tx.send(Control::Stop)?;
    assert!(peer.call("worker.prepare", json!([order, true, [1, 1]]), Duration::from_secs(2)).is_err());
    let mut found = false;
    let mut ended = false;
    run(
        &link,
        spec.clone(),
        rx,
        1,
        Activity::default(),
        |e| panic!("{e:?}"),
        |record, _| {
            match record.update {
                Update::Event(Event::Started { .. }) => panic!("Repeated the start after recovery."),
                Update::Event(Event::Usage(_)) => found = true,
                Update::End(end) => {
                    assert!(end.stopped && end.error.is_none(), "{end:?}");
                    ended = true;
                }
                _ => {}
            }
            true
        },
    )?;
    assert!(found && ended);
    assert!(spec.category("model").join("partial.mph").is_file());
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_only_a_fresh_prepare_refusal_can_end_an_attempt() -> Result {
    let tmp = tempfile::tempdir_in(command::required_replay_home()?)?;
    let mut spec = job(tmp.path(), false, "")?;
    let link = Link::default();
    link.configure(|test_peer, _| Ok(test_peer.clone()));
    let (tx, requests) = channel();
    let (peer, _other) = Peer::pair(
        |_, _, _| Err("No reverse calls.".into()),
        move |_, method, body| {
            tx.send((method.to_string(), body)).unwrap();
            Err("The helper cannot find this attempt.".into())
        },
    );
    link.set(Some(peer.clone()));
    for resume in [None, Some((0, 0)), Some((12, 345))] {
        spec.resume = resume;
        let (_tx, rx) = channel();
        let mut issues = Vec::new();
        let result = run(
            &link,
            spec.clone(),
            rx,
            0,
            Activity::default(),
            |issue| {
                issues.push(issue);
                false
            },
            |_, _| panic!("A refusal cannot confirm a worker event."),
        );
        let (method, body) = requests.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(method, "worker.prepare");
        assert_eq!(body[1], resume.is_some());
        if resume.is_some() {
            result?;
            assert!(matches!(issues.as_slice(), [Update::Unconfirmed { detached: false, .. }]));
        } else {
            assert!(matches!(result, Err(RunError::BeforeLaunch(_))));
            assert!(issues.is_empty());
        }
    }
    peer.close();
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_force_stop_reaches_a_worker_after_an_ordinary_stop_failed() -> Result {
    let tmp = tempfile::tempdir_in(command::required_replay_home()?)?;
    let spec = job(tmp.path(), false, "slow")?;
    let helper = tmp.path().join("helper");
    let dir = helper.join(".remote").join(token(&spec.group)?);
    let status = Order::from_spec(&spec)?.local(&dir, Path::new(""))?.work.join(command::STATUS);
    let transfers = Transfers::default();
    let server = Server::new(helper, PathBuf::new(), transfers.clone())?;
    let (peer, _other) = pair(server, transfers, None);
    let link = Link::default();
    link.configure(|test_peer, _| Ok(test_peer.clone()));
    link.set(Some(peer.clone()));
    let (tx, rx) = channel();
    let mut refused = false;
    let mut started = false;
    let mut ended = false;
    run(
        &link,
        spec.clone(),
        rx,
        0,
        Activity::default(),
        |issue| {
            let Update::Unconfirmed { reason, .. } = issue else { panic!("{issue:?}") };
            assert!(reason.contains("Cannot ask COMSOL to stop"), "{reason}");
            refused = true;
            tx.send(Control::Kill).unwrap();
            true
        },
        |record, _| {
            match record.update {
                Update::Event(Event::Started { .. }) => {
                    assert!(!started);
                    started = true;
                    fs::create_dir(&status).unwrap();
                    tx.send(Control::Stop).unwrap();
                }
                Update::End(end) => {
                    assert!(end.stopped && !ended, "{end:?}");
                    ended = true;
                }
                _ => {}
            }
            true
        },
    )?;
    assert!(started && refused && ended);
    assert!(status.is_dir(), "No repair should be needed to force a stop.");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("controls.json"))?)?;
    assert_eq!(saved["requests"]["stop"], true);
    assert_eq!(saved["requests"]["kill"], true);
    assert!(!spec.category("results").join("tip.csv").exists());
    peer.close();
    Ok(())
}
