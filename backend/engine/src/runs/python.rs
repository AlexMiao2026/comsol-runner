//! A job selects a name. Only this computer's registry can select an executable.

mod probe;
#[cfg(test)]
mod tests;

use comsolq_shared::connection::home;
use comsolq_shared::python::{PythonEnvironment, PythonJob};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const CHECK: Duration = Duration::from_secs(5);
const REFRESH: Duration = Duration::from_secs(300);
const MAX_ENVIRONMENTS: usize = 16;

type Registry = BTreeMap<String, PathBuf>;

fn registry(folder: &Path) -> io::Result<Registry> {
    let file = match File::open(folder.join("python.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Registry::from([("default".into(), probe::default_program()?)]));
        }
        Err(error) => return Err(io::Error::other(format!("Cannot read python.json. {error}"))),
    };
    let mut bytes = Vec::new();
    file.take(65_537).read_to_end(&mut bytes)?;
    if bytes.len() > 65_536 {
        return Err(io::Error::other("Keep python.json within 64 KiB."));
    }
    let entries: Registry = serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::other(format!(
            "Check the names and interpreter paths in python.json at line {}, column {}.",
            error.line(),
            error.column()
        ))
    })?;
    if entries.len() > MAX_ENVIRONMENTS {
        return Err(io::Error::other(format!("Use at most {MAX_ENVIRONMENTS} environments in python.json.")));
    }
    for name in entries.keys() {
        PythonJob::validate_name(name).map_err(io::Error::other)?;
    }
    Ok(entries)
}

#[derive(Default)]
struct Cache {
    checked: Option<Instant>,
    worker: Option<SyncSender<()>>,
    snapshot: Option<Snapshot>,
    advertised: Option<Arc<Vec<PythonEnvironment>>>,
}

struct Snapshot {
    registry: Registry,
    programs: Registry,
    expires: Instant,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

/// Resource reports never wait for a file read or a Python process. Preserve the
/// reference when a refresh finds no changes so the bridge need not resend it.
/// None means the first check is still pending. An empty report disables Python.
pub fn cached_environments() -> Option<Arc<Vec<PythonEnvironment>>> {
    let mut cache = CACHE.lock().unwrap();
    if cache.checked.is_none_or(|last| last.elapsed() >= CHECK) {
        cache.checked = Some(Instant::now());
        if let Err(error) = cache.request_refresh() {
            cache.publish(None, vec![failed("default", error)]);
        }
    }
    cache.advertised.clone()
}

fn refresh() {
    let registered = match registry(&home()) {
        Ok(entries) => entries,
        Err(error) => {
            CACHE.lock().unwrap().publish(None, vec![failed("default", error)]);
            return;
        }
    };
    {
        let cache = CACHE.lock().unwrap();
        if cache.current(&registered) {
            return;
        }
    }
    let mut programs = Registry::new();
    let mut environments = Vec::new();
    for (name, program) in &registered {
        match probe::inspect(name, program) {
            Ok((path, environment)) => {
                programs.insert(name.clone(), path);
                environments.push(environment);
            }
            Err(error) => environments.push(failed(name, error)),
        }
    }
    let snapshot = Snapshot { registry: registered, programs, expires: Instant::now() + REFRESH };
    CACHE.lock().unwrap().publish(Some(snapshot), environments);
}

fn failed(name: &str, error: io::Error) -> PythonEnvironment {
    PythonEnvironment { name: name.into(), error: Some(error.to_string()), ..Default::default() }
}

impl Cache {
    fn request_refresh(&mut self) -> io::Result<()> {
        if let Some(worker) = &self.worker {
            match worker.try_send(()) {
                Ok(()) | Err(TrySendError::Full(())) => return Ok(()),
                Err(TrySendError::Disconnected(())) => self.worker = None,
            }
        }
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("Python environments".into()).spawn(move || {
            refresh();
            while receive.recv().is_ok() {
                refresh();
            }
        })?;
        self.worker = Some(send);
        Ok(())
    }

    fn current(&self, registry: &Registry) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.registry == *registry && Instant::now() < s.expires)
    }

    fn publish(&mut self, snapshot: Option<Snapshot>, environments: Vec<PythonEnvironment>) {
        self.snapshot = snapshot;
        if self.advertised.as_deref() != Some(&environments) {
            self.advertised = Some(Arc::new(environments));
        }
    }

    fn lookup(&self, registered: &Registry, name: &str) -> Option<(PathBuf, PythonEnvironment)> {
        if !self.current(registered) {
            return None;
        }
        let path = self.snapshot.as_ref()?.programs.get(name)?;
        let environment = self.advertised.as_ref()?.iter().find(|env| env.name == name)?;
        Some((path.clone(), environment.clone()))
    }
}

/// Re-read the local allowlist before each launch, including on a helper. Never
/// accept a path or a package report from the sending computer.
pub fn resolve(job: &PythonJob) -> io::Result<(PathBuf, PythonEnvironment)> {
    resolve_in(job, &home())
}

fn resolve_in(job: &PythonJob, folder: &Path) -> io::Result<(PathBuf, PythonEnvironment)> {
    job.validate().map_err(io::Error::other)?;
    let registered = registry(folder)?;
    let name = &job.environment;
    let program = registered
        .get(name)
        .ok_or_else(|| io::Error::other(format!("Python environment {name} is not registered on this computer.")))?;
    let cached = CACHE.lock().unwrap().lookup(&registered, name);
    let (path, environment) = match cached {
        Some((path, environment)) if path.is_file() => (path, environment),
        _ => probe::inspect(name, program)?,
    };
    job.check(&environment).map_err(io::Error::other)?;
    Ok((path, environment))
}
