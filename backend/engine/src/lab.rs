//! Test builds only. The scenario driver copies the binaries into a fresh private directory.
//! The normal SSH route, login services and installed queue are never used here.
use crate::runs::{command, worker::Sample};
use std::path::PathBuf;
use std::{env, fs, io};

pub fn enabled() -> bool {
    env::var_os("COMSOLQ_LAB").is_some()
}

pub fn validate() -> io::Result<()> {
    if !enabled() {
        return Ok(());
    }
    let invalid = || io::Error::other("Expected a private scenario directory and matching test mode.");
    let path = PathBuf::from(env::var_os("COMSOLQ_HOME").ok_or_else(invalid)?);
    let home = path.canonicalize()?;
    let root = home.parent().ok_or_else(invalid)?;
    let temp = env::temp_dir().canonicalize()?;
    let mode = if command::replay_home()?.is_some() { "replay" } else { "solver" };
    if !matches!(home.file_name().and_then(|n| n.to_str()), Some("q" | "h"))
        || root.parent() != Some(temp.as_path())
        || !root.file_name().is_some_and(|n| n.to_string_lossy().starts_with("cq48-"))
        || env::current_exe()?.canonicalize()?.parent() != Some(root)
        || env::var("COMSOLQ_LAB").as_deref() != Ok(mode)
        || env::var_os("COMSOLQ_REPLAY_HELPERS").is_some()
    {
        return Err(invalid());
    }
    Ok(())
}

pub fn synthetic() -> bool {
    env::var("COMSOLQ_LAB").as_deref() == Ok("replay") && env::var_os("COMSOLQ_REPLAY").is_some()
}

/// Substitute only the reading. The real monitor still decides, records and controls the process.
pub fn reading(pid: u32, sample: &mut Sample) -> io::Result<()> {
    let path = comsolq_shared::connection::home().join(format!("sample-{pid}"));
    let value = match fs::read_to_string(&path) {
        Ok(value) => value,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    match value.as_str() {
        "request" => {
            fs::remove_file(path)?;
            sample.memory_mb = 9 * 1024;
        }
        "near-cap" => {
            sample.reserved_mb = Some(4608);
            sample.cap_mb = Some(5120);
        }
        "observe" => {
            // Measure actual working-set growth before converting it to the lab scale.
            let home = comsolq_shared::connection::home();
            let baseline = home.join(format!("baseline-{pid}"));
            if baseline.try_exists()? {
                let before: u64 = fs::read_to_string(baseline)?.parse().map_err(io::Error::other)?;
                let growth = sample.memory_mb.saturating_sub(before);
                if growth >= 18 {
                    let after = sample.memory_mb;
                    sample.memory_mb = growth * 512;
                    let evidence = format!("{before} {after} {}", sample.memory_mb);
                    fs::write(home.join(format!("growth-{pid}")), evidence)?;
                    fs::remove_file(path)?;
                }
            } else {
                fs::write(baseline, sample.memory_mb.to_string())?;
            }
        }
        _ => return Err(io::Error::other("Unknown scenario reading.")),
    }
    Ok(())
}
