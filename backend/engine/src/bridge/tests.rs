use super::*;
use crate::shared::database;
use comsolq_engine::relay::Peer;
use comsolq_shared::connection::{Connection as Socket, Listener};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::thread;

#[test]
fn identity_survives_a_restart_and_cannot_follow_a_different_folder_or_mode() -> Result<()> {
    let home = tempfile::tempdir()?;
    let root = home.path();
    assert!(!installed(root)?);
    let pin = helper::identity(root, "jobs", true)?;
    assert!(installed(root)?);
    assert_eq!(helper::identity(root, "jobs", true)?, pin);
    assert!(helper::identity(root, "jobs", false).is_err());
    assert!(helper::identity(root, "elsewhere", true).is_err());
    fs::hard_link(root.join("helper.json"), root.join("copy"))?;
    assert!(helper::identity(root, "jobs", true).is_err());
    Ok(())
}

#[test]
fn explicit_add_is_the_only_way_to_enable_a_helper_and_its_pin_is_immutable() -> Result<()> {
    let db = database::for_test();
    let pin = Pin { id: "a".repeat(32), folder: "jobs".into(), replay: true };
    register(&db, "lab", &pin, false)?;
    assert_eq!(registered(&db, "lab")?, None);
    register(&db, "lab", &pin, true)?;
    register(&db, "lab", &pin, false)?;
    assert!(register(&db, "other", &pin, true).is_err());
    for other in [
        Pin { id: "b".repeat(32), ..pin.clone() },
        Pin { folder: "elsewhere".into(), ..pin.clone() },
        Pin { replay: false, ..pin.clone() },
    ] {
        assert!(register(&db, "lab", &other, true).is_err());
    }
    assert_eq!(registered(&db, "lab")?, Some(pin));
    Ok(())
}

#[test]
fn replay_mapping_requires_a_separate_approved_helper_home() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let queue = root.join("queue");
    fs::create_dir(&queue)?;
    let mapped = |folder: &Path| {
        let map = json!({"lab": folder}).to_string();
        transport::mapped(&queue, "lab", &map)
    };
    assert!(mapped(&root).is_err());
    assert!(mapped(&queue).is_err());
    assert!(mapped(Path::new("relative")).is_err());
    let nested = queue.join("inside");
    fs::create_dir(&nested)?;
    assert!(mapped(&nested).is_err());
    let other = root.join("other");
    fs::create_dir(&other)?;
    assert!(mapped(&other).is_err());
    helper::identity(&other, "jobs", true)?;
    assert!(mapped(&other).is_err());
    fs::create_dir(other.join("bridge"))?;
    assert_eq!(mapped(&other)?, other);
    assert!(transport::mapped(&queue, "another", &json!({"lab":other}).to_string()).is_err());
    let production = root.join("normal");
    fs::create_dir(&production)?;
    helper::identity(&production, "jobs", false)?;
    fs::create_dir(production.join("bridge"))?;
    assert!(mapped(&production).is_err());
    Ok(())
}

#[test]
fn probe_rejects_conflicting_identity_over_private_sockets() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let listener = Listener::bind(temp.path())?;
    let incoming = thread::spawn(move || {
        Peer::accept(listener.accept().unwrap(), true, |_, _, _| {
            Ok(json!({
                "info": { "system":"macOS 27", "chip":"CPU", "cores":12, "memoryMb":32768, "gpu":null,
                    "folder":"/jobs", "comsol":"", "version":"" },
                "pin": { "id":"a".repeat(32), "folder":"/unexpected", "replay":true }
            }))
        })
        .unwrap()
    });
    let outgoing = Peer::accept(Socket::open(temp.path())?, true, |_, _, _| panic!("Unexpected reverse request"))?;
    let helper = incoming.join().unwrap();
    assert!(Helper::read(&outgoing).is_err());
    outgoing.close();
    helper.close();
    Ok(())
}

#[test]
fn a_missing_identity_must_not_switch_a_helper_to_queue_mode() -> Result<()> {
    let home = tempfile::tempdir()?;
    fs::create_dir(home.path().join("bridge"))?;
    assert!(installed(home.path()).is_err());
    Ok(())
}

#[test]
fn a_connection_sends_python_packages_only_on_change_and_clears_removed_environments() -> Result<()> {
    use crate::settings::python::Advertisement;
    use std::sync::Arc;

    let legacy = Report::read(json!({"usage":{"cores":0.0,"memory":0.0},"disk":10.0,"total":20.0}))?;
    assert!(legacy.python_environments.is_none());
    let environments = Arc::new(vec![PythonEnvironment {
        name: "science".into(),
        version: "3.13".into(),
        platform: "linux".into(),
        packages: [("numpy".into(), "2.0".into())].into(),
        error: None,
    }]);
    let mut connection = Advertisement::default();
    let mut report = |current| {
        let python_environments = connection.update(current);
        json!(Report { sample: legacy.sample, python_environments })
    };
    let first = Report::read(report(environments.clone()))?;
    assert_eq!(first.python_environments.as_ref(), Some(environments.as_ref()));
    assert!(report(environments.clone()).get("python_environments").is_none());
    assert_eq!(Report::read(report(Arc::default()))?.python_environments, Some(vec![]));
    assert!(Advertisement::default().update(environments).is_some());
    Ok(())
}

#[test]
fn malformed_usage_cannot_add_capacity() -> Result<()> {
    let sample = json!({
        "usage":{"cores":2.0,"memory":4.0},
        "disk":10.0, "total":100.0,
        "commit_free_mb":1024, "commit_total_mb":4096,
        "gpu_used_mb":null, "gpu_free_mb":null
    });
    assert!(Report::read(sample.clone())?.sample.gpu_load_at(1_000).is_none());
    for (key, invalid) in [
        ("disk", json!(101.0)),
        ("commit_free_mb", json!(5000)),
        ("gpu_free_mb", json!(u64::MAX)),
        ("gpu_load", json!({"age_ms": 0, "percent": 100.1})),
        ("gpu_load", json!({"age_ms": 0, "percent": -1.0})),
        ("usage", json!({"cores":0.0,"memory":-1.0})),
    ] {
        let mut value = sample.clone();
        value[key] = invalid;
        assert!(Report::read(value).is_err());
    }
    Ok(())
}

#[test]
fn only_confirmed_stops_and_pending_drains_survive_a_restart() -> Result<()> {
    use comsolq_shared::settings::HelperState::*;
    let db = database::for_test();
    for (before, after) in [(Stopped, Stopped), (Draining, Draining), (Connecting, Failed), (Closing, Failed)] {
        lifecycle::save(&db, "lab", Some(before))?;
        lifecycle::recover(&db)?;
        assert_eq!(lifecycle::state(&db, "lab")?, Some(after));
    }
    Ok(())
}
