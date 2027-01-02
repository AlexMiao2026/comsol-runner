//! A fixed script reads installed distribution metadata without importing the packages.

use super::super::command::Invocation;
#[cfg(unix)]
use super::super::unix::Run;
#[cfg(windows)]
use super::super::windows::Run;
use comsolq_shared::python::{PythonEnvironment, package_key};
use serde::Deserialize;
use std::env;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(5);
const REPORT_LIMIT: u64 = 256 * 1024;
const SCRIPT: &str = r#"
import json, sys, sysconfig
from importlib.metadata import distributions
packages = []
for dist in distributions():
    metadata = dist.metadata
    name, version = metadata.get('Name'), metadata.get('Version')
    if name and version:
        packages.append((name, version))
with open('report.json', 'x', encoding='utf-8') as report:
    json.dump(dict(executable=sys.executable, version=sys.version.split()[0],
                   platform=sysconfig.get_platform(), packages=packages), report)
"#;

#[derive(Deserialize)]
struct Report {
    executable: PathBuf,
    version: String,
    platform: String,
    packages: Vec<(String, String)>,
}

pub(super) fn default_program() -> io::Result<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let mut folders: Vec<_> = env::split_paths(&path).filter(|p| p.is_absolute()).collect();
    #[cfg(windows)]
    {
        // Store shortcuts can prompt for an installation instead of running Python.
        folders.retain(|folder| !folder.to_string_lossy().to_ascii_lowercase().contains(r"\microsoft\windowsapps"));
        if let Some(root) = env::var_os("SystemRoot") {
            folders.push(root.into());
        }
    }
    #[cfg(target_os = "macos")]
    {
        // The login service can have only the system search path.
        folders.retain(|folder| folder != Path::new("/usr/bin"));
        folders.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into(), "/usr/bin".into()]);
    }
    #[cfg(target_os = "linux")]
    folders.push("/usr/bin".into());
    let names: &[&str] = if cfg!(windows) { &["python.exe", "py.exe"] } else { &["python3"] };
    for name in names {
        if let Some(path) = folders.iter().map(|folder| folder.join(name)).find(|p| p.is_absolute() && p.is_file()) {
            return Ok(path);
        }
    }
    Err(io::Error::other("Python was not found. Set an interpreter path in python.json."))
}

pub(super) fn inspect(name: &str, program: &Path) -> io::Result<(PathBuf, PythonEnvironment)> {
    if !program.is_absolute() || !program.is_file() {
        return Err(io::Error::other("Set the full path of an installed interpreter in python.json."));
    }
    let folder = tempfile::tempdir()?;
    let mut call = Invocation {
        program: program.into(),
        args: vec!["-I".into(), "-B".into(), "-c".into(), SCRIPT.into()],
        folder: folder.path().into(),
    };
    if cfg!(windows) && program.file_name().is_some_and(|name| name.eq_ignore_ascii_case("py.exe")) {
        call.args.insert(0, "-3".into());
    }
    run_probe(&call, TIMEOUT)?;
    let file = File::open(folder.path().join("report.json"))
        .map_err(|_| io::Error::other("No Python report. Check that this interpreter runs Python 3.8 or later."))?;
    let mut bytes = Vec::new();
    file.take(REPORT_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > REPORT_LIMIT {
        return Err(io::Error::other("The Python package report exceeds 256 KiB."));
    }
    parse_report(name, &bytes)
}

fn parse_report(name: &str, bytes: &[u8]) -> io::Result<(PathBuf, PythonEnvironment)> {
    let report: Report = serde_json::from_slice(bytes)?;
    if !report.executable.is_absolute() || !report.executable.is_file() {
        return Err(io::Error::other("Python did not report a usable interpreter path."));
    }
    let mut environment = PythonEnvironment {
        name: name.into(),
        version: report.version,
        platform: report.platform,
        ..Default::default()
    };
    for (package, version) in report.packages {
        // Keep the first match in Python's search order.
        environment.packages.entry(package_key(&package)).or_insert(version);
    }
    Ok((report.executable, environment))
}

fn run_probe(call: &Invocation, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let group = &mut Run::start_measurement(call, &call.folder.join("probe.log"), 512)?;
    let result = loop {
        match group.measurement_ended() {
            Ok(true) => break Ok(()),
            Err(error) => break Err(error),
            Ok(false) if Instant::now() >= deadline => {
                break Err(io::Error::new(io::ErrorKind::TimedOut, "The Python environment check timed out."));
            }
            Ok(false) => std::thread::park_timeout(Duration::from_millis(20)),
        }
    };
    group.stop_measurement()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_versions_follow_distribution_search_order() -> io::Result<()> {
        let data = serde_json::json!({
            "executable": env::current_exe()?,
            "version": "3.13.1",
            "platform": "linux-x86_64",
            "packages": [["Scikit_.Learn", "1.8.2"], ["scikit-learn", "1.7.1"]]
        });
        let (_, environment) = parse_report("science", &serde_json::to_vec(&data)?)?;
        assert_eq!(environment.packages.len(), 1);
        assert_eq!(environment.packages["scikit-learn"], "1.8.2");
        assert!(serde_json::to_value(environment)?.get("executable").is_none());
        Ok(())
    }

    #[test]
    fn a_probe_has_a_deadline_and_releases_its_work_folder() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let call = Invocation {
            program: default_program()?,
            args: vec!["-I".into(), "-B".into(), "-c".into(), "import time; time.sleep(10)".into()],
            folder: folder.path().into(),
        };
        let error = run_probe(&call, Duration::from_millis(50)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        folder.close()
    }
}
