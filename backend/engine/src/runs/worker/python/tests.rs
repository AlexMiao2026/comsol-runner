use super::*;
use crate::runs::command::SCRIPT_LOG;
use crate::runs::worker::{Control, Event, RunError, logs::Logs, run_checked, tests::fixture};
use std::fs;
use std::io::Write;
use std::sync::mpsc::channel;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn staged(script: &str) -> Result<(tempfile::TempDir, Spec)> {
    let root = tempfile::tempdir()?;
    let mut spec = fixture(root.path(), false, "")?;
    spec.script = "fan-noise.py".into();
    spec.class.clone_from(&spec.script);
    spec.gpu_able = false;
    spec.params = vec![("seed_id".into(), "004".into()), ("label".into(), "tip \"A\" \\ 2 µm".into())];
    spec.patterns = vec!["tip.csv".into()];
    spec.python =
        Some(PythonJob { inputs: vec!["blade.py".into()], outputs: spec.patterns.clone(), ..Default::default() });
    fs::write(spec.folder.join("original").join(&spec.script), script)?;
    fs::write(spec.folder.join("original/blade.py"), "VALUE = 17\n")?;
    spec.python_originals = crate::runs::transfer::manifest(
        &spec.folder,
        vec!["original/blade.py".into(), format!("original/{}", spec.script)],
    )?;
    Ok((root, spec))
}

#[test]
fn isolated_script_imports_staged_modules_and_recovers_after_exit() -> Result {
    let (_root, mut spec) = staged(
        r#"
import json, os, sys
from pathlib import Path
from blade import VALUE
assert sys.flags.isolated and sys.dont_write_bytecode
assert sys.argv == ["fan-noise.py"]
assert not Path("input.csv").exists()
assert json.loads(os.environ["COMSOLQ_PARAMS"]) == {"seed_id": "004", "label": 'tip "A" \\ 2 µm'}
for name in ("COMSOLQ_CORES", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "OMP_NUM_THREADS",
             "VECLIB_MAXIMUM_THREADS", "NUMEXPR_NUM_THREADS", "BLIS_NUM_THREADS"):
    assert os.environ[name] == "2"
Path("tip.csv").write_text(str(VALUE) + ",2")
raise SystemExit(0)
"#,
    )?;
    let (_tx, rx) = channel();
    let first = run_checked(spec.clone(), rx, |event| !matches!(event, Event::Collecting));
    assert!(matches!(first, Err(RunError::Unconfirmed(_))), "{first:?}");
    spec.resume = Some((0, 0));
    let (_tx, rx) = channel();
    let end = run_checked(spec.clone(), rx, |event| {
        assert!(!matches!(event, Event::Started { .. }));
        true
    })?;
    assert!(end.error.is_none() && !end.stopped, "{end:?}");
    assert_eq!(fs::read_to_string(spec.category("results").join("tip.csv"))?, "17,2");
    let log = fs::read_to_string(spec.category("logs").join(SCRIPT_LOG))?;
    let report = log.lines().find_map(|line| line.strip_prefix("COMSOLQ_RUNTIME ")).unwrap();
    let runtime: serde_json::Value = serde_json::from_str(report)?;
    assert_eq!(runtime["cores"], 2);
    assert_eq!(runtime["name"], "default");
    assert!(runtime["version"].as_str().unwrap().starts_with("3."));
    assert!(!spec.work.join("__pycache__").exists());
    Ok(())
}

#[test]
fn failed_output_cannot_satisfy_a_retry() -> Result {
    let (_root, mut spec) = staged(
        r#"
from pathlib import Path
if Path.cwd().name == "attempt-1":
    Path("tip.csv").write_text("1,2")
    raise RuntimeError("test crash")
Path("tip.csv").write_text("3,4")
"#,
    )?;
    let (_tx, rx) = channel();
    let end = run_checked(spec.clone(), rx, |_| true)?;
    assert_eq!(end.exit, Some(1));
    assert_eq!(end.error.as_deref().and_then(diagnostic), Some("Python exited with code 1. See script.log."));
    assert!(!spec.category("results").join("tip.csv").exists());
    assert_eq!(fs::read_to_string(spec.work.join("tip.csv"))?, "1,2");
    spec.number = 2;
    spec.work = spec.category("other").join("attempt-2");
    let (_tx, rx) = channel();
    let end = run_checked(spec.clone(), rx, |_| true)?;
    assert!(end.error.is_none() && !end.stopped && end.exit == Some(0), "{end:?}");
    assert_eq!(fs::read_to_string(spec.category("results").join("tip.csv"))?, "3,4");
    assert!(fs::read_to_string(spec.category("logs").join("script-1.log"))?.contains("test crash"));
    Ok(())
}

#[test]
fn short_python_jobs_report_final_cpu_and_peak_memory() -> Result {
    let (_root, spec) = staged(
        r#"
from pathlib import Path
data = bytearray(16 * 1024 * 1024)
for offset in range(0, len(data), 4096):
    data[offset] = 1
score = sum(i * i for i in range(400000))
Path("tip.csv").write_text(f"{len(data)},{score}")
"#,
    )?;
    let (_tx, rx) = channel();
    let mut last = None;
    let end = run_checked(spec.clone(), rx, |event| {
        if let Event::Progress { progress, .. } = event {
            last = Some(progress);
        }
        true
    })?;
    assert!(end.error.is_none() && !end.stopped, "{end:?}");
    let last = last.unwrap();
    assert!(last.cpu_seconds.is_some_and(|cpu| cpu > 0.) && last.peak_memory_mb >= 16, "{last:?}");
    let usage = fs::read_to_string(spec.category("logs").join("usage.csv"))?;
    assert!(usage.lines().next().unwrap().ends_with("cpu_seconds,peak_memory_mb,peak_reserved_mb"), "{usage}");
    let cpu = usage.lines().last().unwrap().rsplit(',').nth(2).unwrap();
    assert!(cpu.parse::<f64>()? > 0., "{usage}");
    Ok(())
}

#[test]
fn memory_failure_is_safe_to_report_and_eligible_for_retry() -> Result {
    for script in [
        "raise MemoryError('test details')\n",
        "raise RuntimeError('SUPERLU_MALLOC fails for buf in int32Malloc() at line 152')\n",
    ] {
        let (_root, spec) = staged(script)?;
        let (_tx, rx) = channel();
        let end = run_checked(spec, rx, |_| true)?;
        let error = end.error.as_deref().unwrap();
        assert_eq!(diagnostic(error), Some(PYTHON_MEMORY_ERROR));
        assert_eq!(crate::runs::logs::memory_failure(error), Some(false));
    }
    let (_root, spec) = staged("raise RuntimeError('Factor is exactly singular')\n")?;
    let (_tx, rx) = channel();
    let end = run_checked(spec, rx, |_| true)?;
    assert_eq!(end.error.as_deref(), Some("Python exited with code 1. See script.log."));
    Ok(())
}

#[test]
#[cfg(windows)]
fn a_single_allocation_larger_than_the_job_cap_reports_memory_failure() -> Result {
    let (_root, spec) = staged("data = bytearray(256 * 1024 * 1024)\n")?;
    let (tx, rx) = channel();
    tx.send(Control::Cap(96))?;
    let end = run_checked(spec, rx, |_| true)?;
    assert_eq!(end.error.as_deref(), Some(PYTHON_MEMORY_ERROR));
    Ok(())
}

#[test]
fn stop_ends_the_process_without_a_comsol_status_file() -> Result {
    let (_root, spec) = staged("import time\ntime.sleep(10)\n")?;
    let (tx, rx) = channel();
    let end = run_checked(spec.clone(), rx, |event| {
        if matches!(event, Event::Started { .. }) {
            tx.send(Control::Stop).unwrap();
        }
        true
    })?;
    assert!(end.stopped && end.exit != Some(0), "{end:?}");
    assert!(!spec.work.join(crate::runs::command::STATUS).exists());
    Ok(())
}

#[test]
fn only_python_progress_counts_and_completion_cannot_mask_a_failure() -> Result {
    let root = tempfile::tempdir()?;
    let mut logs = Logs::new("sweep");
    let mut log = fs::File::create(root.path().join(SCRIPT_LOG))?;
    write!(log, "ALL DONE\n[percent] 88\nCOMSOLQ_PROGRESS 42 working\nCOMSOLQ_PROGRESS 1")?;
    logs.read_python(root.path(), false)?;
    assert!(logs.progress.started && !logs.progress.all_done);
    assert_eq!(logs.progress.percent(1., None), Some(42));
    write!(log, "02\nCOMSOLQ_PROGRESS 9\nCOMSOLQ_PROGRESS -1\n")?;
    logs.read_python(root.path(), false)?;
    assert_eq!(logs.progress.percent(2., None), Some(42));
    assert_eq!(failure(&logs.progress, None, true).as_deref(), Some(UNKNOWN_EXIT));
    write!(log, "COMSOLQ_PROGRESS 100\nCOMSOLQ_COMPLETED")?;
    logs.read_python(root.path(), true)?;
    assert_eq!(logs.progress.percent(3., None), Some(99));
    assert!(failure(&logs.progress, None, true).is_none());
    assert!(failure(&logs.progress, None, false).is_some());
    assert!(failure(&logs.progress, Some(2), true).is_some());
    assert!(diagnostic("Python exited with code 2. See script.log.\nother").is_none());
    assert!(diagnostic("Python exited with code 0. See script.log.").is_none());
    Ok(())
}

#[cfg(unix)]
#[test]
fn unjoined_python_child_is_stopped_before_collection_even_after_detach() -> Result {
    use std::time::{Duration, Instant};

    for detached in [false, true] {
        let (_root, mut spec) = staged(
            r#"
import fcntl, subprocess
with open("tip.csv", "w") as output:
    output.write("1,2")
    fcntl.flock(output.fileno(), fcntl.LOCK_EX)
    subprocess.Popen(["/bin/sleep", "10"], pass_fds=(output.fileno(),))
"#,
        )?;
        if detached {
            let (_tx, rx) = channel();
            let first = run_checked(spec.clone(), rx, |event| !matches!(event, Event::Started { .. }));
            assert!(matches!(first, Err(RunError::Unconfirmed(_))), "{first:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !matches!(spec.recover((0, 0)), Ok(None)) {
                assert!(Instant::now() < deadline, "the detached process group did not finish");
                std::thread::park_timeout(Duration::from_millis(10));
            }
            spec.resume = Some((0, 0));
        }
        let (_tx, rx) = channel();
        let end = run_checked(spec.clone(), rx, |event| {
            assert!(!matches!(event, Event::Collecting));
            true
        })?;
        assert_eq!(end.error.as_deref().and_then(diagnostic), Some(PYTHON_GROUP_ERROR), "{end:?}");
        assert!(!spec.category("results").join("tip.csv").exists());
        // The child inherited this lock. Its descriptor must already be closed.
        fs::File::open(spec.work.join("tip.csv"))?.try_lock()?;
    }
    Ok(())
}
