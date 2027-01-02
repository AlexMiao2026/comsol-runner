use super::*;
use std::fs;

#[test]
fn only_named_interpreters_from_the_local_registry_are_eligible() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("python.json");
    let default = PythonJob::default();
    for invalid in [r#"{"../other":"python"}"#, "null", "[]", "{"] {
        fs::write(&file, invalid)?;
        assert!(registry(folder.path()).is_err());
    }
    fs::write(&file, "{}")?;
    assert!(registry(folder.path())?.is_empty());
    assert!(resolve_in(&default, folder.path()).unwrap_err().to_string().contains("not registered"));
    fs::write(&file, r#"{"default":"python -c print(1)"}"#)?;
    assert!(resolve_in(&default, folder.path()).unwrap_err().to_string().contains("full path"));

    let entries: Registry = (0..=MAX_ENVIRONMENTS).map(|index| (format!("env{index}"), "python".into())).collect();
    fs::write(&file, serde_json::to_vec(&entries)?)?;
    assert!(registry(folder.path()).unwrap_err().to_string().contains("at most"));
    fs::write(&file, vec![b' '; 65_537])?;
    assert!(registry(folder.path()).unwrap_err().to_string().contains("64 KiB"));
    Ok(())
}

#[test]
fn refresh_reuses_equal_reports_but_never_reuses_a_removed_interpreter() {
    let mut cache = Cache::default();
    assert!(cache.advertised.is_none());
    cache.publish(None, vec![]);
    assert!(cache.advertised.as_ref().unwrap().is_empty());
    let registered = Registry::from([("science".into(), "local".into())]);
    let snapshot = |expires| Snapshot { registry: registered.clone(), programs: registered.clone(), expires };
    let report = PythonEnvironment { name: "science".into(), version: "3.13".into(), ..Default::default() };
    cache.publish(Some(snapshot(Instant::now() + REFRESH)), vec![report.clone()]);
    let original = cache.advertised.clone().unwrap();
    assert_eq!(cache.lookup(&registered, "science").unwrap().1, report);
    assert!(cache.lookup(&Registry::new(), "science").is_none());
    let changed = Registry::from([("science".into(), "other".into())]);
    assert!(cache.lookup(&changed, "science").is_none());
    cache.publish(Some(snapshot(Instant::now())), vec![report]);
    assert!(Arc::ptr_eq(&original, cache.advertised.as_ref().unwrap()));
    assert!(cache.lookup(&registered, "science").is_none());
    cache.publish(None, vec![]);
    assert!(!Arc::ptr_eq(&original, cache.advertised.as_ref().unwrap()));
}

#[test]
fn installed_python_reports_the_actual_interpreter_and_platform() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let registered = registry(folder.path())?;
    assert_eq!(registered.len(), 1);
    let file = folder.path().join("python.json");
    fs::write(&file, serde_json::to_vec(&Registry::from([("science".into(), registered["default"].clone())]))?)?;
    let job = PythonJob { environment: "science".into(), ..Default::default() };
    let (program, report) = resolve_in(&job, folder.path())?;
    assert!(program.is_absolute() && program.is_file());
    assert_eq!(report.name, "science");
    assert!(report.version.starts_with("3."));
    assert!(!report.platform.is_empty());
    assert!(report.error.is_none());
    assert!(report.packages.values().all(|version| !version.is_empty()));
    fs::write(&file, "{}")?;
    assert!(resolve_in(&job, folder.path()).is_err());
    Ok(())
}
