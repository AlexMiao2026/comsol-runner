use super::*;
use command::SAVED_MODEL;
use std::path::Path;
use std::sync::mpsc::channel;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn fixture(root: &Path, batch: bool, case: &str) -> Result<Spec> {
    let folder = root.canonicalize()?.join("J2");
    fs::create_dir(&folder)?;
    for dir in ["original", "other", "logs", "results", "model"] {
        fs::create_dir(folder.join(dir))?;
    }
    let id = if batch { "J2.3" } else { "J2" };
    let mut other = folder.join("other");
    if batch {
        other.push(id);
        fs::create_dir(&other)?;
    }
    let source = format!("//RUN kind sweep\n//RUN out tip.csv field.png\n//REPLAY {case}\n");
    fs::write(folder.join("original/Tip.java"), &source)?;
    fs::write(folder.join("original/input.csv"), "999")?;
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe];
    bytes.extend(source.as_bytes());
    fs::write(other.join("Tip.class"), bytes)?;
    Ok(Spec {
        id: id.into(),
        display_id: None,
        folder,
        work: other.join("attempt-1"),
        number: 1,
        group: format!("comsolq-worker-{}-{}", std::process::id(), root.file_name().unwrap().to_string_lossy()),
        comsol: PathBuf::new(),
        python: None,
        python_originals: vec![],
        class: "Tip.class".into(),
        script: "Tip.java".into(),
        kind: "sweep".into(),
        study: None,
        params: vec![("hmax".into(), "2 [mm]".into())],
        patterns: vec!["tip.csv".into(), "field.png".into()],
        cores: 2,
        gpu: false,
        gpu_able: true,
        java_io: false,
        keep_model: false,
        resume: None,
    })
}

fn collect_files(spec: &Spec, write: impl FnOnce(&Path) -> io::Result<()>) -> Result<End> {
    spec.validate()?;
    fs::create_dir(&spec.work)?;
    let inputs = spec.inputs()?;
    write(&spec.work)?;
    let (_tx, rx) = channel();
    let mut end = End::default();
    collect::finish(spec, &inputs, &mut end, &mut Requests::default(), &rx)?;
    Ok(end)
}

#[test]
fn runner_log_carries_the_display_id_without_renaming_the_job_folder() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), true, "")?;
    spec.display_id = Some("FN8.1.1-W".into());
    collect_files(&spec, |work| {
        fs::write(work.join("tip.csv"), "1,2")?;
        fs::write(work.join("field.png"), "image")
    })?;
    let log = fs::read_to_string(spec.folder.join("logs/J2.3/runner.log"))?;
    assert!(log.starts_with("[FN8.1.1-W] [J2.3] [Attempt 1]"));
    Ok(())
}

#[test]
fn wildcards_exclude_inputs_and_bad_extras_do_not_fail_the_run() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), true, "")?;
    spec.patterns = vec!["tip*.csv".into(), "tip-1.csv".into()];
    let end = collect_files(&spec, |work| {
        fs::write(work.join("tip-1.csv"), "1,2")?;
        fs::write(work.join("extra.png"), "unverified")?;
        fs::write(work.join(SAVED_MODEL), "model")?;
        fs::create_dir(work.join("tmp"))?;
        fs::write(work.join("tmp/data.bin"), "1")
    })?;
    assert!(end.error.is_none());
    assert_eq!(end.files.iter().filter(|f| f.category == "results").count(), 2);
    assert!(end.files.iter().all(|f| f.path.starts_with("J2.3/") && f.sha256.as_ref().unwrap().len() == 64));
    assert!(end.files.iter().any(|f| f.path == "J2.3/attempt-1/tmp/data.bin"));
    assert!(!spec.work.join(SAVED_MODEL).exists());
    assert_eq!(fs::read_to_string(spec.folder.join("original/input.csv"))?, "999");
    Ok(())
}

#[test]
fn a_failed_export_set_leaves_the_result_names_free_for_a_retry() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), true, "")?;
    spec.patterns = vec!["tip.csv".into(), "field.csv".into()];
    let first = collect_files(&spec, |work| fs::write(work.join("tip.csv"), "1,2"))?;
    assert!(first.error.is_some());
    assert!(first.files.iter().any(|f| f.category == "other" && f.path == "J2.3/attempt-1/tip.csv"));
    assert!(!spec.category("results").join("tip.csv").exists());
    spec.number = 2;
    spec.work = spec.category("other").join("attempt-2");
    let second = collect_files(&spec, |work| {
        fs::write(work.join("tip.csv"), "3,4")?;
        fs::write(work.join("field.csv"), "5,6")
    })?;
    assert!(second.error.is_none(), "{second:?}");
    assert_eq!(fs::read_to_string(spec.category("results").join("tip.csv"))?, "3,4");
    assert!(spec.category("logs").join("runner-1.log").exists());
    Ok(())
}

#[test]
fn every_problem_has_a_file_and_evidence() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.patterns = vec!["input*.csv".into(), "mode*.csv".into()];
    let end = collect_files(&spec, |work| {
        fs::write(work.join("mode1.csv"), "")?;
        fs::write(work.join("mode2.csv"), "header")?;
        fs::write(work.join(SAVED_MODEL), "partial")
    })?;
    assert!(end.error.is_some());
    let errors = end.files.iter().filter(|file| file.problem.is_some()).collect::<Vec<_>>();
    assert_eq!(errors.len(), 3);
    assert_eq!(errors.iter().filter(|file| file.sha256.is_none()).count(), 1);
    assert_eq!(fs::read_to_string(spec.category("model").join("partial.mph"))?, "partial");
    Ok(())
}

#[test]
fn new_job_storage_requires_a_local_checked_parent() -> Result {
    let root = tempfile::tempdir()?;
    let base = root.path().canonicalize()?;
    let jobs = base.join("first/jobs");
    assert!(check_folder(&jobs).is_err());
    ensure_folder(&jobs)?;
    ensure_folder(&jobs)?;
    check_folder(&jobs)?;
    assert!(ensure_folder(Path::new("jobs")).is_err());
    #[cfg(unix)]
    {
        let alias = base.join("alias");
        std::os::unix::fs::symlink(&jobs, &alias)?;
        assert!(ensure_folder(&alias.join("outside")).is_err());
        assert!(!jobs.join("outside").exists());
    }
    Ok(())
}

#[test]
fn never_uses_links_or_overwrites_an_existing_result() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.patterns = vec!["tip.csv".into()];
    let target = spec.category("results").join("tip.csv");
    fs::write(&target, "99")?;
    assert!(collect_files(&spec, |work| fs::write(work.join("tip.csv"), "2")).is_err());
    assert_eq!(fs::read_to_string(&target)?, "99");
    assert_eq!(fs::read_to_string(spec.work.join("tip.csv"))?, "2");
    fs::hard_link(&target, spec.work.join(STATUS))?;
    assert!(request_stop(&spec).is_err());
    assert_eq!(fs::read_to_string(&target)?, "99");
    spec.work = spec.folder.join("other/../original");
    assert!(spec.validate().is_err());
    #[cfg(unix)]
    {
        let link = root.path().join("elsewhere");
        std::os::unix::fs::symlink(&spec.folder, &link)?;
        assert!(check_folder(&link.join("other")).is_err());
    }
    Ok(())
}

#[test]
fn earlier_logs_remain_when_a_job_restarts() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.number = 2;
    spec.work = spec.category("other").join("attempt-2");
    fs::write(spec.category("logs").join(BATCH_LOG), "before")?;
    fs::write(spec.category("logs").join(paths::USAGE), "before")?;
    let end = collect_files(&spec, |work| {
        fs::write(work.join(paths::USAGE), "after")?;
        fs::write(work.join(BATCH_LOG), "after")
    })?;
    assert!(end.files.iter().any(|f| f.category == "logs" && f.path == "usage-1.csv"));
    assert_eq!(fs::read_to_string(spec.category("logs").join(paths::USAGE))?, "after");
    assert!(end.files.iter().any(|f| f.path == "batch-1.log"));
    assert_eq!(fs::read_to_string(spec.category("logs").join("batch-1.log"))?, "before");
    assert_eq!(fs::read_to_string(spec.category("logs").join(BATCH_LOG))?, "after");
    Ok(())
}

#[test]
fn memory_retry_keeps_incomplete_exports_apart() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.number = 2;
    spec.work = spec.category("other").join("attempt-2");
    spec.validate()?;
    fs::create_dir(&spec.work)?;
    let inputs = spec.inputs()?;
    fs::write(spec.category("model").join("partial.mph"), "earlier")?;
    fs::write(spec.work.join(SAVED_MODEL), "current")?;
    fs::write(spec.work.join("tip.csv"), "1,2")?;
    let (_tx, rx) = channel();
    let mut end = End { error: Some("Out of memory.".into()), ..Default::default() };
    collect::finish(&spec, &inputs, &mut end, &mut Requests::default(), &rx)?;
    assert!(end.files.iter().any(|a| a.category == "other" && a.path == "attempt-2/tip.csv"));
    assert_eq!(fs::read_to_string(spec.category("model").join("partial-1.mph"))?, "earlier");
    assert_eq!(fs::read_to_string(spec.category("model").join("partial.mph"))?, "current");
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_usage_and_live_controls() -> Result {
    let home = command::required_replay_home()?;
    let root = tempfile::tempdir_in(&home)?;
    let spec = fixture(root.path(), false, "slow")?;
    let usage = spec.category("logs").join(paths::USAGE);
    let (tx, rx) = channel();
    if cfg!(windows) {
        tx.send(Control::Cap(256))?;
    }
    let mut samples = Vec::new();
    let end = run_checked(spec, rx, |event| {
        if let Event::Usage(sample) = event {
            if sample.warning.is_some() && !cfg!(target_os = "linux") {
                tx.send(Control::Kill).unwrap();
            } else if samples.is_empty() {
                tx.send(Control::Freeze(true)).unwrap();
            } else if sample.frozen {
                if cfg!(windows) {
                    tx.send(Control::Cap(320)).unwrap();
                }
                tx.send(Control::Freeze(false)).unwrap();
            } else {
                tx.send(Control::Stop).unwrap();
            }
            samples.push(sample);
        }
        true
    })?;
    assert!(end.stopped && end.error.is_none(), "{end:?}");
    assert!(samples.len() >= 3 && samples[1].frozen && !samples[2].frozen, "{samples:?}");
    assert_eq!(samples[0].cap_mb, cfg!(windows).then_some(256));
    assert_eq!(samples[2].cap_mb, cfg!(windows).then_some(320));
    assert_eq!(samples[2].reserved_mb.is_some(), cfg!(windows));
    assert!(end.files.iter().any(|f| f.category == "logs" && f.path == paths::USAGE));
    let csv = fs::read_to_string(usage)?;
    assert!(csv.lines().count() >= 2);
    assert_eq!(csv.lines().filter(|s| s.starts_with("unix_ms,")).count(), 1);
    Ok(())
}

// Only the explicit replay check starts a child. Even a bad fixture has no installation path.
#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_failures_are_not_successful_exit_codes() -> Result {
    let home = command::required_replay_home()?;
    for (case, reason) in [
        ("missing", "not written"),
        ("empty", "empty"),
        ("blank", "blank"),
        ("no-numbers", "no numbers"),
        ("no-marker", "ALL DONE"),
        ("fail", "Entity has no selection"),
        ("nonconverge", "not converge"),
    ] {
        let root = tempfile::tempdir_in(&home)?;
        let spec = fixture(root.path(), false, case)?;
        let (_tx, rx) = channel();
        let end = run_checked(spec, rx, |_| true)?;
        assert_eq!(end.exit, Some(0));
        assert!(end.error.as_ref().is_some_and(|e| e.contains(reason)), "{case}: {end:?}");
        assert!(end.files.iter().any(|a| a.path == SCRIPT_LOG));
        if !matches!(case, "fail") {
            assert!(end.files.iter().any(|a| a.path == "partial.mph"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_with_keep_changed_during_a_solve() -> Result {
    let home = command::required_replay_home()?;
    let root = tempfile::tempdir_in(&home)?;
    let spec = fixture(root.path(), true, "")?;
    let (tx, rx) = channel();
    let mut events = vec![];
    let end = run_checked(spec, rx, |e| {
        if matches!(e, Event::Started { .. }) {
            tx.send(Control::Keep(true)).unwrap();
        }
        events.push(e);
        true
    })?;
    assert!(end.error.is_none(), "{end:?}");
    assert!(matches!(events.last(), Some(Event::Collecting)));
    assert!(events.iter().any(|e| matches!(e, Event::Progress { percent: Some(99), .. })));
    assert!(end.files.iter().any(|f| f.path == "J2.3/Tip-result_store.mph"));
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_reattach_by_journal_and_stop() -> Result {
    let home = command::required_replay_home()?;
    for kill in [false, true] {
        let root = tempfile::tempdir_in(&home)?;
        let mut spec = fixture(root.path(), false, "slow")?;
        let (_tx, rx) = channel();
        let mut saved = (0, 0);
        assert!(matches!(
            run_checked(spec.clone(), rx, |e| {
                if let Event::Started { pid, created } = e {
                    saved = (pid, created);
                }
                false
            }),
            Err(RunError::Unconfirmed(_))
        ));
        assert_ne!(saved, (0, 0));
        assert!(spec.recover((saved.0, saved.1 + 1)).is_err());
        spec.resume = Some(if kill { saved } else { (0, 0) });
        let (tx, rx) = channel();
        let mut signaled = false;
        let end = run_checked(spec, rx, |e| {
            if let Event::Started { pid, created } = e {
                assert_eq!(saved, (pid, created));
            }
            if matches!(e, Event::Progress { .. }) && !signaled {
                tx.send(if kill { Control::Kill } else { Control::Stop }).unwrap();
                signaled = true;
            }
            true
        })?;
        assert!(signaled && end.stopped, "{end:?}");
        assert_eq!(end.files.iter().any(|f| f.path == "partial.mph"), !kill);
    }
    Ok(())
}

#[test]
fn interrupted_collection_recovers_only_the_same_files() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.patterns = vec!["tip.csv".into()];
    let write = |work: &Path| -> io::Result<()> {
        fs::write(work.join("tip.csv"), "1,2")?;
        fs::write(work.join(BATCH_LOG), "Started")?;
        fs::write(work.join(SCRIPT_LOG), "[config] {}\nALL DONE\n")
    };
    let first = collect_files(&spec, write)?;
    assert!(first.error.is_none());
    spec.resume = Some((0, 0));
    recovery::restore(&spec)?;
    let mut end = End::default();
    let (_tx, rx) = channel();
    collect::finish(&spec, &spec.inputs()?, &mut end, &mut Requests::default(), &rx)?;
    assert!(end.error.is_none());
    assert_eq!(first.files.len(), end.files.len());
    let file = spec.category("results").join("tip.csv");
    fs::rename(&file, spec.folder.join("saved.csv"))?;
    fs::write(&file, "another file")?;
    assert!(recovery::restore(&spec).is_err());
    assert_eq!(fs::read_to_string(file)?, "another file");
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_completed_during_restart_does_not_launch_twice() -> Result {
    let home = command::required_replay_home()?;
    let root = tempfile::tempdir_in(&home)?;
    let mut spec = fixture(root.path(), false, "")?;
    let (_tx, rx) = channel();
    assert!(run_checked(spec.clone(), rx, |event| !matches!(event, Event::Collecting)).is_err());
    spec.resume = Some((0, 0));
    let (_tx, rx) = channel();
    let end = run_checked(spec, rx, |event| {
        assert!(!matches!(event, Event::Started { .. }));
        true
    })?;
    assert!(end.error.is_none(), "{end:?}");
    assert!(end.files.iter().any(|file| file.path == "tip.csv"));
    Ok(())
}

#[test]
fn only_a_new_attempt_can_fail_before_launch() -> Result {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.patterns.clear();
    let (_tx, rx) = channel();
    assert!(matches!(run_checked(spec.clone(), rx, |_| true), Err(RunError::BeforeLaunch(_))));
    spec.resume = Some((0, 0));
    let (tx, rx) = channel();
    tx.send(Control::Kill)?;
    assert!(matches!(run_checked(spec, rx, |_| true), Err(RunError::Unconfirmed(_))));
    Ok(())
}

#[cfg(windows)]
mod windows_startup {
    use super::*;
    use std::ffi::OsString;

    #[test]
    #[ignore = "started by the worker restart tests"]
    fn stand_in() {
        std::thread::park_timeout(Duration::from_secs(20));
    }

    struct Child(Identity);

    impl Drop for Child {
        fn drop(&mut self) {
            if let Ok(child) = Run::reopen(&self.0) {
                let _ = child.terminate();
                let _ = child.wait(Duration::from_secs(5));
            }
        }
    }

    fn interrupt(root: &Path, hold: bool) -> Result<(Spec, Child)> {
        let mut spec = fixture(root, false, "")?;
        fs::create_dir(&spec.work)?;
        File::create_new(spec.work.join(paths::JOURNAL))?;
        let (program, args) = if hold {
            let args = ["--ignored", "--exact", "runs::worker::tests::windows_startup::stand_in"];
            (std::env::current_exe()?, args.map(OsString::from).to_vec())
        } else {
            // A freshly linked copy of the test binary can stall before its test harness starts.
            // The completed case needs a short-lived process with a verifiable successful exit.
            let sort =
                PathBuf::from(std::env::var_os("SystemRoot").ok_or("Missing SystemRoot.")?).join("System32/sort.exe");
            fs::write(spec.work.join("input.txt"), "b\r\na\r\n")?;
            (sort, vec![OsString::from("input.txt")])
        };
        let log = spec.work.join(SCRIPT_LOG);
        let child = Run::start_without_console(&program, &args, &spec.work, &log, &spec.group)?;
        let saved = Child(child.identity().clone());
        if !hold {
            assert_eq!(child.wait(Duration::from_secs(5))?, Some(0));
            assert_eq!(fs::read_to_string(log)?.lines().collect::<Vec<_>>(), ["a", "b"]);
        }
        // Drop every parent handle before writing the identity or reporting Started.
        drop(child);
        spec.resume = Some((0, 0));
        Ok((spec, saved))
    }

    #[test]
    fn empty_journal() -> Result {
        let root = tempfile::tempdir()?;
        let (spec, child) = interrupt(root.path(), true)?;
        let found = spec.recover((0, 0))?.expect("the original worker is still running");
        assert_eq!(found.identity(), &child.0);
        assert_eq!(found.wait(Duration::ZERO)?, None);
        drop(found);
        assert_eq!(fs::read(spec.work.join(paths::JOURNAL))?, serde_json::to_vec(&child.0)?);
        let (tx, rx) = channel();
        tx.send(Control::Kill)?;
        let mut started = Vec::new();
        let end = run_checked(spec, rx, |event| {
            if let Event::Started { pid, created } = event {
                started.push((pid, created));
            }
            true
        })?;
        assert_eq!(started, [(child.0.pid, child.0.created)]);
        assert!(end.stopped && end.exit == Some(1), "{end:?}");
        assert!(Run::recover(&child.0)?.is_none());
        Ok(())
    }

    #[test]
    fn partial_journal() -> Result {
        let root = tempfile::tempdir()?;
        let (spec, child) = interrupt(root.path(), true)?;
        let wrong = format!(r#"{{"pid":{},"created":"#, child.0.pid + 1);
        fs::write(spec.work.join(paths::JOURNAL), &wrong)?;
        assert!(spec.recover((0, 0)).is_err());
        assert_eq!(fs::read_to_string(spec.work.join(paths::JOURNAL))?, wrong);
        let prefix = format!(r#"{{"pid":{},"created":"#, child.0.pid);
        fs::write(spec.work.join(paths::JOURNAL), prefix)?;
        let found = spec.recover((0, 0))?.expect("the original worker is still running");
        assert_eq!(found.identity(), &child.0);
        Ok(())
    }

    #[test]
    fn mismatched_identity() -> Result {
        let root = tempfile::tempdir()?;
        let other_root = tempfile::tempdir()?;
        let (spec, child) = interrupt(root.path(), true)?;
        let (_, other) = interrupt(other_root.path(), true)?;
        let journal = spec.work.join(paths::JOURNAL);
        for wrong in [
            Identity { created: child.0.created + 1, ..child.0.clone() },
            Identity { job: spec.group.clone(), ..other.0.clone() },
        ] {
            fs::write(&journal, serde_json::to_vec(&wrong)?)?;
            let (tx, rx) = channel();
            tx.send(Control::Kill)?;
            let result = run_checked(spec.clone(), rx, |_| panic!("Cannot control a mismatched process."));
            assert!(matches!(result, Err(RunError::Unconfirmed(_))), "{result:?}");
        }
        assert_eq!(Run::reopen(&child.0)?.wait(Duration::ZERO)?, None);
        assert_eq!(Run::reopen(&other.0)?.wait(Duration::ZERO)?, None);
        Ok(())
    }

    #[test]
    fn a_missing_job_does_not_prove_the_worker_exited() -> Result {
        let root = tempfile::tempdir()?;
        let (mut spec, child) = interrupt(root.path(), true)?;
        spec.group.push_str("-unavailable");
        let id = Identity { job: spec.group.clone(), ..child.0.clone() };
        fs::write(spec.work.join(paths::JOURNAL), serde_json::to_vec(&id)?)?;
        spec.resume = Some((id.pid, id.created));
        let (tx, rx) = channel();
        tx.send(Control::Kill)?;
        let result = run_checked(spec, rx, |_| panic!("Cannot control a process without its job."));
        assert!(matches!(result, Err(RunError::Unconfirmed(ref e)) if e.contains("job is unavailable")));
        assert_eq!(Run::reopen(&child.0)?.wait(Duration::ZERO)?, None);
        Ok(())
    }

    #[test]
    fn failed_stop_keeps_the_same_process_alive() -> Result {
        let root = tempfile::tempdir()?;
        let (mut spec, child) = interrupt(root.path(), true)?;
        fs::write(spec.work.join(paths::JOURNAL), serde_json::to_vec(&child.0)?)?;
        spec.resume = Some((child.0.pid, child.0.created));
        fs::create_dir(spec.work.join(STATUS))?;
        let (tx, rx) = channel();
        tx.send(Control::Stop)?;
        let mut started = None;
        let result = run_checked(spec.clone(), rx, |event| {
            if let Event::Started { pid, created } = event {
                started = Some((pid, created));
            }
            true
        });
        assert_eq!(started, spec.resume, "{result:?}");
        assert!(
            matches!(result, Err(RunError::Unconfirmed(ref e)) if e.contains("Cannot ask COMSOL to stop")),
            "{result:?}"
        );
        let found = spec.recover((child.0.pid, child.0.created))?.unwrap();
        assert_eq!(found.wait(Duration::ZERO)?, None);
        Ok(())
    }

    #[test]
    fn completed_during_restart() -> Result {
        let root = tempfile::tempdir()?;
        let (spec, child) = interrupt(root.path(), false)?;
        assert!(spec.recover((0, 0)).is_err());
        fs::write(spec.work.join(paths::JOURNAL), serde_json::to_vec(&child.0)?)?;
        assert!(spec.recover((0, 0))?.is_none());
        Ok(())
    }
}
