//! Two starts of the same Windows task, in a disposable folder prepared by tools/check_restart.ps1.

use comsolq_engine::runs::windows::{Identity, Run};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, Prefix};
use std::process::{self, ExitCode};
use std::time::{Duration, Instant};
use std::{env, fs, io};

// Start at the second frequency so a parameter printed during setup cannot trigger the restart.
const SECOND_HZ: f64 = 100.0;
const LAST_HZ: f64 = 400.0;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    engine_pid: u32,
    run: Identity,
    frequency_hz: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_code: Option<u32>,
}

pub fn run(folder: &Path, bin: &Path) -> ExitCode {
    let Some(name) = probe_name(folder) else {
        return ExitCode::FAILURE;
    };
    let lock =
        OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(folder.join("probe.lock"));
    let result = match &lock {
        Ok(_) => probe(folder, bin, &format!(r"Local\{name}")),
        Err(error) => Err(io::Error::other(format!("Cannot lock the probe folder. {error}"))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = publish(folder, "error.txt", error.to_string().as_bytes(), None);
            ExitCode::FAILURE
        }
    }
}

fn local(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
}

fn probe_name(folder: &Path) -> Option<&str> {
    let name = folder.file_name()?.to_str()?;
    let suffix = name.strip_prefix("comsolq-probe-")?;
    if suffix.len() != 32 || !suffix.bytes().all(|b| b.is_ascii_hexdigit()) || !local(folder) {
        return None;
    }
    let temp = env::temp_dir().canonicalize().ok()?;
    (folder.parent()?.canonicalize().ok()? == temp && folder.canonicalize().ok()? == temp.join(name)).then_some(name)
}

fn probe(folder: &Path, bin: &Path, job: &str) -> io::Result<()> {
    let running = folder.join("running.json");
    if running.try_exists()? {
        let saved: Record = serde_json::from_slice(&fs::read(running)?)?;
        if saved.run.job != job || saved.exit_code.is_some() {
            return Err(io::Error::other("The run does not belong to this probe."));
        }
        let run = Run::reopen(&saved.run)?;
        clean_up_on_error(&run, recover(folder, &run, saved.frequency_hz))
    } else {
        // Keep this file even if the engine dies between starting COMSOL and saving its identity.
        File::create_new(folder.join("launch"))
            .map_err(|error| io::Error::other(format!("Cannot claim a new launch. {error}")))?
            .sync_all()?;
        let run = start(folder, bin, job)?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let result = wait_for_frequency(folder, &run, SECOND_HZ, deadline)
            .and_then(|hz| record(folder, "running.json", &run, hz, None));
        clean_up_on_error(&run, result)
    }
}

fn start(folder: &Path, bin: &Path, job: &str) -> io::Result<Run> {
    let program = bin.join("comsolbatch.exe");
    let class = folder.join("TipSweep.class");
    let mut magic = [0; 4];
    if !local(bin) || !program.is_file() || !class.symlink_metadata()?.is_file() {
        return Err(io::Error::other("Expected local comsolbatch.exe and TipSweep.class."));
    }
    File::open(&class)?.read_exact(&mut magic)?;
    if magic != [0xca, 0xfe, 0xba, 0xbe] {
        return Err(io::Error::other("TipSweep.class is not a Java class."));
    }
    for name in ["script.log", "batch.log", "tip.csv", "field.png", "recovered.json", "progress.json", "finished.json"]
    {
        if folder.join(name).try_exists()? {
            return Err(io::Error::other(format!("The probe folder already contains {name}.")));
        }
    }
    let batch = folder.join("batch");
    fs::create_dir(&batch)?;
    let args: [OsString; _] = [
        "-classpathadd".into(),
        folder.into(),
        "-np".into(),
        "2".into(),
        "-migrateprefs".into(),
        "off".into(),
        "-prefsdir".into(),
        batch.join("prefs").into(),
        "-configuration".into(),
        batch.join("configuration").into(),
        "-data".into(),
        batch.join("data").into(),
        "-tmpdir".into(),
        batch.join("tmp").into(),
        "-recoverydir".into(),
        batch.join("recovery").into(),
        "-batchlog".into(),
        folder.join("batch.log").into(),
        "-nosave".into(),
        "-inputfile".into(),
        class.into(),
        "gpu=off".into(),
        // Give Task Scheduler time to start the next engine before the last frequency.
        "hmax=1[mm]".into(),
    ];
    Run::start(&program, &args, folder, &folder.join("script.log"), job)
}

fn frequency(folder: &Path) -> io::Result<Option<f64>> {
    let bytes = match fs::read(folder.join("batch.log")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // A write can still be in progress. Read only complete lines from this small sweep.
    let log = String::from_utf8_lossy(&bytes);
    let Some((complete, _)) = log.rsplit_once('\n') else { return Ok(None) };
    Ok(complete
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("Parameter freq = ")?.split_whitespace().next()?.parse().ok()))
}

fn wait_for_frequency(folder: &Path, run: &Run, target: f64, deadline: Instant) -> io::Result<f64> {
    while Instant::now() < deadline {
        if let Some(code) = run.wait(Duration::from_millis(100))? {
            return Err(io::Error::other(format!("COMSOL exited with code {code} before observing {target} Hz.")));
        }
        if let Some(hz) = frequency(folder)?.filter(|hz| *hz >= target) {
            return Ok(hz);
        }
    }
    Err(io::Error::other(format!("Timed out waiting for {target} Hz in batch.log.")))
}

fn recover(folder: &Path, run: &Run, saved_hz: f64) -> io::Result<()> {
    let hz = frequency(folder)?.ok_or_else(|| io::Error::other("Missing frequency at restart."))?;
    if saved_hz < SECOND_HZ || hz < saved_hz || hz >= LAST_HZ {
        return Err(io::Error::other(format!("Expected a restart during the sweep. Saw {saved_hz} then {hz} Hz.")));
    }
    record(folder, "recovered.json", run, hz, None)?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let last = wait_for_frequency(folder, run, LAST_HZ, deadline)?;
    record(folder, "progress.json", run, last, None)?;
    let code = run
        .wait(deadline.saturating_duration_since(Instant::now()))?
        .ok_or_else(|| io::Error::other("COMSOL timed out."))?;
    if code != 0 {
        return Err(io::Error::other(format!("COMSOL exited with code {code}.")));
    }
    let bytes = fs::read(folder.join("script.log"))?;
    let log = String::from_utf8_lossy(&bytes);
    if !log.lines().any(|line| line.trim() == "ALL DONE") || log.matches("[config]").count() != 1 {
        return Err(io::Error::other("Expected one TipSweep run and ALL DONE in script.log."));
    }
    for name in ["tip.csv", "field.png"] {
        let file = folder.join(name).symlink_metadata()?;
        if !file.is_file() || file.len() == 0 {
            return Err(io::Error::other(format!("Expected a nonempty {name}.")));
        }
    }
    record(folder, "finished.json", run, last, Some(code))
}

fn record(folder: &Path, name: &str, run: &Run, frequency_hz: f64, exit_code: Option<u32>) -> io::Result<()> {
    let record = Record { engine_pid: process::id(), run: run.identity().clone(), frequency_hz, exit_code };
    publish(folder, name, &serde_json::to_vec(&record)?, exit_code.is_none().then_some(run))
}

fn publish(folder: &Path, name: &str, bytes: &[u8], live: Option<&Run>) -> io::Result<()> {
    let path = folder.join(name);
    if path.try_exists()? {
        return Err(io::Error::other(format!("Already recorded {name}.")));
    }
    let pending = path.with_extension("tmp");
    let mut file = File::create_new(&pending)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if let Some(run) = live
        && let Some(code) = run.wait(Duration::ZERO)?
    {
        return Err(io::Error::other(format!("COMSOL exited with code {code} before {name}.")));
    }
    fs::rename(pending, path)
}

fn clean_up_on_error(run: &Run, result: io::Result<()>) -> io::Result<()> {
    let Err(error) = result else { return Ok(()) };
    match run.terminate().and_then(|()| run.wait(Duration::from_secs(5))) {
        Ok(Some(_)) => Err(error),
        Ok(None) => Err(io::Error::other(format!("{error} COMSOL did not stop."))),
        Err(reason) => Err(io::Error::other(format!("{error} Could not stop COMSOL. {reason}"))),
    }
}
