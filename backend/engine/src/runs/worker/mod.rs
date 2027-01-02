//! One blocking worker per attempt. Only the engine thread writes to the database.

mod collect;
mod paths;
pub mod python;
mod recovery;
pub mod remote;
pub mod size;
mod tails;
pub use tails::log_lines;
#[cfg(test)]
mod tests;
mod usage;
pub use paths::{check_folder, ensure_folder, identity, open_linked_pair, open_regular, reserved};

use super::command::{self, BATCH_LOG, SCRIPT_LOG, STATUS};
use super::logs;
#[cfg(unix)]
use super::unix::{Identity, Run};
#[cfg(windows)]
use super::windows::{Identity, Run};
use comsolq_shared::python::PythonJob;
use comsolq_shared::queue::Param;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::task::Poll;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Spec {
    pub id: String,
    /// The queue's frozen experiment label for this attempt. Never part of a path or process name.
    pub display_id: Option<String>,
    pub folder: PathBuf,
    pub work: PathBuf,
    pub group: String,
    pub number: u32,
    pub comsol: PathBuf,
    pub python: Option<PythonJob>,
    /// Sizes and SHA-256 values saved at submission, relative to the job folder.
    pub python_originals: super::transfer::Manifest,
    pub class: String,
    pub script: String,
    pub kind: String,
    pub study: Option<String>,
    pub params: Vec<Param>,
    pub patterns: Vec<String>,
    pub cores: u32,
    pub gpu: bool,
    pub gpu_able: bool,
    pub java_io: bool,
    pub keep_model: bool,
    /// None starts a new attempt. (0, 0) means the engine restarted before recording Started.
    pub resume: Option<(u32, u64)>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Control {
    Stop,
    Kill,
    Keep(bool),
    /// Send before starting a Windows worker to cap the job before its first instruction.
    Cap(u64),
    Freeze(bool),
}

/// One reading for the whole run. Memory and limits use 1,048,576 bytes per MB.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Sample {
    pub cores: f64,
    #[serde(default)]
    pub unavailable: bool,
    pub memory_mb: u64,
    pub reserved_mb: Option<u64>,
    pub gpu_mb: Option<u64>,
    pub request_mb: Option<u64>,
    pub cap_mb: Option<u64>,
    pub frozen: bool,
    pub warning: Option<String>,
}

impl Sample {
    pub fn in_use(&self) -> comsolq_shared::queue::InUse {
        comsolq_shared::queue::InUse {
            cores: self.cores,
            memory: self.memory_mb as f64 / 1024.,
            commit: self.reserved_mb.map(|mb| mb as f64 / 1024.),
        }
    }

    pub fn near_commit_cap(&self) -> bool {
        self.reserved_mb.zip(self.cap_mb).is_some_and(|(used, cap)| cap > 0 && used >= cap - cap / 5)
    }
}

/// Take free and limit from the same system snapshot, before reserving space for other programs.
pub fn commit_mb() -> Option<(u64, u64)> {
    #[cfg(all(windows, feature = "test-lab"))]
    if crate::lab::synthetic() {
        let path = comsolq_shared::connection::home().join("commit-pressure");
        let free = match fs::read_to_string(path).as_deref() {
            Ok("hold") => 2048,
            Ok("freeze") => 1280,
            Ok("stop") => 512,
            _ => 28 * 1024,
        };
        return Some((free, 32 * 1024));
    }
    #[cfg(windows)]
    {
        super::windows::commit_mb()
    }
    #[cfg(unix)]
    {
        None
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Event {
    Started { pid: u32, created: u64 },
    Usage(Sample),
    Progress { progress: Box<logs::Progress>, percent: Option<u8> },
    Collecting,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct End {
    pub exit: Option<u32>,
    pub error: Option<String>,
    pub stopped: bool,
    pub files: Vec<Artifact>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Artifact {
    pub category: String,
    pub path: String,
    pub bytes: u64,
    /// Only a missing result has no checksum. A bad result also carries the reason.
    pub sha256: Option<String>,
    pub problem: Option<String>,
}

fn arguments(class: &str, script: &str, study: Option<&str>, params: &[Param]) -> io::Result<Vec<String>> {
    let mut args = Vec::new();
    if class == "RunModel.class" {
        let tag = study.filter(|s| *s != "look").ok_or_else(|| io::Error::other("Choose the study to solve."))?;
        args.extend([script.to_owned(), tag.to_owned()]);
    }
    args.extend(params.iter().map(|(key, value)| format!("{key}={value}")));
    Ok(args)
}

impl Spec {
    fn launch(&self, requests: &mut Requests, launched: &mut bool, usage: &mut usage::Monitor) -> io::Result<Run> {
        let call = if let Some(job) = &self.python {
            python::invocation(self, job)?
        } else {
            let args = arguments(&self.class, &self.script, self.study.as_deref(), &self.params)?;
            command::Comsol::new(&self.comsol)?.batch(&self.work, &self.class, self.cores, self.java_io, &args)?
        };
        let mut journal = File::create_new(self.work.join(paths::JOURNAL))?;
        let run = Run::start_with_cap(
            &call.program,
            &call.args,
            &self.work,
            &self.work.join(SCRIPT_LOG),
            &self.group,
            requests.cap.take(),
            launched,
        )?;
        #[cfg(unix)]
        let run = run.watch_python_group(self.python.is_some());
        if let Err(e) = serde_json::to_writer(&mut journal, run.identity())
            .map_err(io::Error::other)
            .and_then(|()| journal.sync_all())
        {
            // Keep the trusted handle. Started can still save this identity in the queue or helper.
            usage.warning(format!("Cannot save the process identity in the run folder. {e}"));
        }
        Ok(run)
    }

    fn recover(&self, saved: (u32, u64)) -> io::Result<Option<Run>> {
        let journal = open_regular(&self.work.join(paths::JOURNAL))?;
        let mut bytes = Vec::new();
        (&journal).take(4096).read_to_end(&mut bytes)?;
        let id = serde_json::from_slice::<Identity>(&bytes);
        #[cfg(windows)]
        if id.as_ref().is_err_and(|error| error.is_eof()) {
            return self.repair_identity(saved, journal, &bytes);
        }
        let id = id?;
        if id.job != self.group || id.pid < 2 || id.created == 0 || (saved != (0, 0) && saved != (id.pid, id.created)) {
            return Err(io::Error::other("The saved process does not match this attempt."));
        }
        // It may have finished while the engine was down. Never start it again.
        #[cfg(unix)]
        if self.python.is_some() {
            return Run::recover_python(&id);
        }
        Run::recover(&id)
    }

    #[cfg(windows)]
    fn repair_identity(&self, saved: (u32, u64), journal: File, prefix: &[u8]) -> io::Result<Option<Run>> {
        use std::io::Write;
        use std::os::windows::fs::MetadataExt;

        let run = match saved {
            (0, 0) => Run::discover(&self.group, journal.metadata()?.creation_time())?,
            (pid, created) if pid >= 2 && created != 0 => {
                Run::reopen(&Identity { pid, created, job: self.group.clone() })?
            }
            _ => return Err(io::Error::other("The saved process identity is incomplete.")),
        };
        let bytes = serde_json::to_vec(run.identity())?;
        let suffix = bytes
            .strip_prefix(prefix)
            .ok_or_else(|| io::Error::other("The incomplete process identity does not match the saved Windows job."))?;
        // Append only missing bytes. Never truncate a conflicting record or follow a replaced path.
        let mut writer = paths::open_checked(&self.work.join(paths::JOURNAL), true)?;
        let mut current = Vec::new();
        (&writer).take(4096).read_to_end(&mut current)?;
        if identity(&writer)? != identity(&journal)? || current != prefix {
            return Err(io::Error::other("The saved process identity changed during recovery."));
        }
        writer.write_all(suffix)?;
        writer.sync_all()?;
        Ok(Some(run))
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Requests {
    stop: bool,
    kill: bool,
    keep: bool,
    cap: Option<u64>,
    freeze: Option<bool>,
}

impl Requests {
    fn push(&mut self, control: Control) {
        match control {
            Control::Stop => self.stop = true,
            Control::Kill => self.kill = true,
            Control::Keep(keep) => self.keep = keep,
            Control::Cap(mb) => self.cap = Some(mb),
            Control::Freeze(freeze) => self.freeze = Some(freeze),
        }
    }

    fn receive(&mut self, controls: &Receiver<Control>) -> io::Result<()> {
        loop {
            match controls.try_recv() {
                Ok(c) => self.push(c),
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err(detached()),
            }
        }
    }

    fn stopped(&self) -> bool {
        self.stop || self.kill
    }
}

fn detached() -> io::Error {
    io::Error::other("The engine disconnected. Leave this attempt for recovery.")
}

fn monitor(
    spec: &Spec,
    mut process: Option<Run>,
    mut usage: usage::Monitor,
    requests: &mut Requests,
    controls: &Receiver<Control>,
    send: &mut impl FnMut(Event) -> bool,
) -> io::Result<End> {
    let mut logs = logs::Logs::new(&spec.kind);
    let mut end = End::default();
    if process.is_none() {
        end.exit = recovery::restore(spec)?;
    }
    let start = Instant::now();
    let mut killed = false;
    let mut _awake = None;
    if let Some(child) = process.as_ref() {
        let id = child.identity();
        if !send(Event::Started { pid: id.pid, created: id.created }) {
            return Err(detached());
        }
        match child.awake() {
            Ok(guard) => _awake = Some(guard),
            Err(e) => usage.warning(format!("Cannot prevent idle sleep. {e}")),
        }
    }
    let mut last = None;
    let mut reported_peak = 0;
    loop {
        requests.receive(controls)?;
        let ended = match process.as_mut() {
            Some(child) => match child.poll()? {
                Poll::Pending => false,
                Poll::Ready(code) => {
                    end.exit = code;
                    true
                }
            },
            None => true,
        };
        // COMSOL may hold its log exclusively for a short time. A final read is mandatory.
        let mut read = || -> io::Result<bool> {
            check_folder(&spec.work)?;
            paths::exists(&spec.work.join(SCRIPT_LOG))?;
            if spec.python.is_some() {
                return logs.read_python(&spec.work, ended);
            }
            paths::exists(&spec.work.join(BATCH_LOG))?;
            logs.read(&spec.work, ended)
        };
        let read_logs = read();
        if !ended
            && !requests.kill
            && let Some(child) = &process
        {
            usage.tick(child, requests, &mut logs.progress, start, send)?;
        }
        if ended
            && spec.python.is_some()
            && let Some(child) = &process
        {
            usage.final_sample(child, &mut logs.progress);
        }
        match read_logs {
            Ok(changed) => {
                let percent = logs.progress.percent(usage.active(start).as_secs_f64(), None);
                // The Windows job can see a short allocation between two live readings.
                let peak = logs.progress.peak_reserved_mb;
                if changed || percent != last || ended || peak.saturating_sub(reported_peak) >= 64 {
                    if !send(Event::Progress { progress: Box::new(logs.progress.clone()), percent }) {
                        return Err(detached());
                    }
                    reported_peak = peak;
                }
                last = percent;
            }
            Err(e) if ended => {
                let runtime = if spec.python.is_some() { "Python" } else { "COMSOL" };
                end.error = Some(format!("Cannot read the {runtime} logs. {e}"));
            }
            Err(_) => {}
        }
        if ended {
            usage.finish(send)?;
            break;
        }
        if (requests.kill || requests.stop && spec.python.is_some()) && !killed {
            if let Some(child) = &process {
                child.terminate()?;
                #[cfg(feature = "test-lab")]
                if crate::lab::synthetic() {
                    let id = child.identity();
                    let file = comsolq_shared::connection::home().join(format!("killed-{}", id.pid));
                    fs::write(file, id.created.to_string())?;
                }
                killed = true;
            }
        } else if requests.stop && !killed {
            // Startup can replace an early stop request with COMSOL's initial status.
            request_stop(spec).map_err(|e| io::Error::other(format!("Cannot ask COMSOL to stop. {e}")))?;
        }
        match controls.recv_timeout(Duration::from_millis(250)) {
            Ok(control) => requests.push(control),
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => return Err(detached()),
        }
    }
    end.stopped = requests.stopped();
    if !end.stopped && end.error.is_none() {
        end.error = if spec.python.is_some() {
            python::failure(&logs.progress, end.exit, spec.resume.is_some())
        } else {
            logs.success(&spec.params).err()
        };
        if end.error.is_none() && !send(Event::Collecting) {
            return Err(detached());
        }
    }
    Ok(end)
}

fn request_stop(spec: &Spec) -> io::Result<()> {
    check_folder(&spec.work)?;
    let path = spec.work.join(STATUS);
    if paths::exists(&path)? {
        let mut text = String::new();
        open_regular(&path)?.take(128).read_to_string(&mut text)?;
        if text.trim() == "Stop 100" {
            return Ok(());
        }
    }
    command::stop(&spec.work)
}

#[derive(Debug)]
pub enum RunError {
    BeforeLaunch(String),
    Unconfirmed(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BeforeLaunch(reason) | Self::Unconfirmed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for RunError {}

/// Dropping the control sender or returning false detaches. The next engine can reopen the same run.
pub fn run_checked(
    mut spec: Spec,
    controls: Receiver<Control>,
    mut send: impl FnMut(Event) -> bool,
) -> Result<End, RunError> {
    // The platform sets this immediately after spawning, before even reading the creation time.
    let mut launched = spec.resume.is_some();
    execute(&mut spec, &controls, &mut send, &mut launched).map_err(|error| {
        let reason = format!("Cannot run {}. {error}", spec.id);
        if launched { RunError::Unconfirmed(reason) } else { RunError::BeforeLaunch(reason) }
    })
}

fn execute(
    spec: &mut Spec,
    controls: &Receiver<Control>,
    send: &mut impl FnMut(Event) -> bool,
    launched: &mut bool,
) -> io::Result<End> {
    check_folder(&spec.folder)?;
    if let Some(home) = command::replay_home()?
        && !spec.folder.canonicalize()?.starts_with(home)
    {
        return Err(io::Error::other("Replay must stay inside COMSOLQ_HOME."));
    }
    spec.validate()?;
    if spec.patterns.is_empty() {
        return Err(io::Error::other("No results were listed."));
    }
    for name in &spec.patterns {
        super::outputs::pattern(name).map_err(io::Error::other)?;
    }
    if spec.gpu_able {
        spec.params.push(("gpu".into(), if spec.gpu { "on" } else { "off" }.into()));
    }
    let mut requests = Requests { keep: spec.keep_model, ..Default::default() };
    if spec.resume.is_none() {
        requests.receive(controls)?;
        if requests.stopped() {
            return Ok(End { stopped: true, ..Default::default() });
        }
        fs::create_dir(&spec.work)?;
    }
    check_folder(&spec.work)?;
    let inputs = spec.inputs()?;
    requests.receive(controls)?;
    let mut usage = usage::Monitor::default();
    let process = match spec.resume {
        Some(saved) => {
            let process = spec.recover(saved)?;
            if let Some(child) = &process {
                // A damaged log must not prevent monitoring the live run.
                match usage::Monitor::open(spec) {
                    Ok(monitor) => usage = monitor,
                    Err(e) => usage.warning(format!("Cannot reopen usage.csv. {e}")),
                }
                #[cfg(windows)]
                {
                    requests.cap = None;
                    if let Err(e) = child.clear_solve_cap() {
                        usage.warning(format!("Cannot release the old Windows Commit limit. {e}"));
                    }
                }
                #[cfg(unix)]
                let _ = child;
            }
            process
        }
        None if requests.stopped() => {
            spec.discard_inputs(&inputs)?;
            return Ok(End { stopped: true, ..Default::default() });
        }
        None => {
            usage = usage::Monitor::open(spec)?;
            Some(spec.launch(&mut requests, launched, &mut usage)?)
        }
    };
    let mut end = monitor(spec, process, usage, &mut requests, controls, send)?;
    if let Err(e) = collect::finish(spec, &inputs, &mut end, &mut requests, controls) {
        end.error = Some(format!("Cannot collect {}. {e}", spec.id));
    }
    Ok(end)
}
