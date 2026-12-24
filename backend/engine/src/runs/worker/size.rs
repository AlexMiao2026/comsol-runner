//! A mesh probe owns its private folder and process group until the group has stopped.

use super::{BATCH_LOG, Run, SCRIPT_LOG, arguments, check_folder, command, logs, paths};
use comsolq_shared::queue::Param;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CORES: u32 = 2;
pub const MEMORY_MB: u64 = 4 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Control {
    cancel: AtomicBool,
    usage: Mutex<super::Sample>,
}

impl Control {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn usage(&self) -> super::Sample {
        self.usage.lock().unwrap().clone()
    }
}

pub struct Model<'a> {
    pub comsol: &'a Path,
    pub original: &'a Path,
    pub compiled: &'a Path,
    pub class: &'a str,
    pub script: &'a str,
    pub kind: &'a str,
    pub study: Option<&'a str>,
    pub params: &'a [Param],
    pub gpu_able: bool,
    pub java_io: bool,
}

#[derive(Debug)]
pub struct Measurement {
    pub unknowns: u64,
    pub elements: Option<u64>,
    pub elapsed: Duration,
    pub solver_work: bool,
}

impl Model<'_> {
    pub fn measure(&self, parent: &Path) -> io::Result<Measurement> {
        self.measure_until(parent, &Control::default())
    }

    pub fn measure_until(&self, parent: &Path, cancel: &Control) -> io::Result<Measurement> {
        check_cancel(cancel)?;
        if self.kind == "images" {
            return Err(io::Error::other("An image export has no mesh to measure."));
        }
        for folder in [parent, self.original, self.compiled] {
            check_folder(folder)?;
        }
        let folder = tempfile::Builder::new().prefix(".measure-").tempdir_in(parent)?;
        let work = folder.path();
        let mut params = self.params.to_owned();
        if self.gpu_able {
            params.push(("gpu".into(), "off".into()));
        }
        let args = arguments(self.class, self.script, self.study, &params)?;
        let call =
            command::Comsol::new(self.comsol)?.batch_mode(work, self.class, CORES, self.java_io, &args, false)?;
        paths::inputs(self.original, self.compiled, self.class, self.script, Some(work))?;
        let result = probe(&call, self.kind, &params, TIMEOUT, cancel);
        folder.close()?;
        result
    }
}

struct Group(Option<Run>);

impl Group {
    fn stop(&mut self) -> io::Result<()> {
        if let Some(run) = self.0.as_mut() {
            run.stop_measurement()?;
            self.0 = None;
        }
        Ok(())
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn check_cancel(cancel: &Control) -> io::Result<()> {
    if cancel.cancelled() {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "The mesh measurement was cancelled."));
    }
    Ok(())
}

fn probe(
    call: &command::Invocation,
    kind: &str,
    params: &[Param],
    timeout: Duration,
    cancel: &Control,
) -> io::Result<Measurement> {
    check_cancel(cancel)?;
    let start = Instant::now();
    let run = Run::start_measurement(call, &call.folder.join(SCRIPT_LOG), MEMORY_MB)?;
    let mut group = Group(Some(run));
    let mut logs = logs::Logs::new(kind);
    let result = watch(group.0.as_ref().unwrap(), &call.folder, &mut logs, start + timeout, cancel);
    group.stop()?;
    let unknowns = result?;
    // The first flush can already include an iteration. Check the last bytes after all writers exit.
    read(&call.folder, &mut logs, true)?;
    let progress = &logs.progress;
    if progress.all_done || progress.total.is_some_and(|total| progress.done >= total) {
        return Err(io::Error::other("COMSOL finished before the measurement could stop it."));
    }
    logs.check_config(params).map_err(io::Error::other)?;
    Ok(Measurement {
        unknowns,
        elements: progress.elements,
        elapsed: start.elapsed(),
        solver_work: progress.first_solve_over
            || progress.done > 0
            || progress.iterations > 0
            || progress.factorizing(),
    })
}

fn read(work: &Path, logs: &mut logs::Logs, ended: bool) -> io::Result<()> {
    check_folder(work)?;
    for name in [BATCH_LOG, SCRIPT_LOG] {
        paths::exists(&work.join(name))?;
    }
    logs.read(work, ended)?;
    Ok(())
}

fn watch(run: &Run, work: &Path, logs: &mut logs::Logs, deadline: Instant, cancel: &Control) -> io::Result<u64> {
    #[cfg(windows)]
    if run.counters()?.cap_mb != Some(MEMORY_MB) {
        return Err(io::Error::other("Windows did not set the 4 GB measurement limit."));
    }
    #[cfg(windows)]
    let changes = crate::runs::windows::LogChanges::new(work)?;
    let mut previous = (Instant::now(), 0.);
    loop {
        check_cancel(cancel)?;
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "The mesh did not finish within the time limit."));
        }
        let ended = run.measurement_ended()?;
        match read(work, logs, ended) {
            Err(e) if !ended && e.kind() == io::ErrorKind::PermissionDenied => (),
            Err(e) => return Err(e),
            Ok(()) => {
                let p = &logs.progress;
                if let Some(error) = &p.error {
                    return Err(io::Error::other(error.clone()));
                }
                if ended || p.all_done {
                    return Err(io::Error::other("COMSOL did not report a mesh size in time to stop before solving."));
                }
                if let Some(n) = p.unknowns {
                    return Ok(n);
                }
                if p.factorizing() || p.first_solve_over || p.iterations > 0 {
                    return Err(io::Error::other("COMSOL started solving without reporting a mesh size."));
                }
            }
        }
        let now = Instant::now();
        if cfg!(unix) || now - previous.0 >= Duration::from_millis(250) {
            let counters = match run.counters() {
                // The child can exit between the last log read and the counter sample.
                Err(e) if e.kind() == io::ErrorKind::NotFound && run.measurement_ended()? => continue,
                result => result?,
            };
            if cfg!(unix) && counters.memory >= MEMORY_MB * 1024 * 1024 {
                return Err(io::Error::other("The mesh reached the 4 GB measurement limit."));
            }
            if now - previous.0 >= Duration::from_millis(250) {
                let mut usage = cancel.usage.lock().unwrap();
                usage.cores = (counters.cpu - previous.1).max(0.) / (now - previous.0).as_secs_f64();
                usage.memory_mb = counters.memory.div_ceil(1024 * 1024);
                usage.reserved_mb = counters.committed.map(|n| n.div_ceil(1024 * 1024));
                previous = (now, counters.cpu);
            }
        }
        #[cfg(windows)]
        changes.wait(deadline.saturating_duration_since(Instant::now()))?;
        #[cfg(unix)]
        std::thread::park_timeout(Duration::from_millis(10).min(deadline.saturating_duration_since(Instant::now())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, thread};

    #[test]
    #[ignore = "started inside a private measurement group"]
    fn child() {
        if env::args().any(|a| a == "fail") {
            fs::write(BATCH_LOG, "Error running java class.\nEntity has no selection.").unwrap();
            return;
        }
        if env::args().any(|a| matches!(a.as_str(), "marker" | "late" | "finished")) {
            println!("\n[config] {{gpu=off}}");
            if env::args().any(|a| a == "finished") {
                println!("ALL DONE");
            }
            let extra = if env::args().any(|a| a == "late") { "Iter   SolEst\n  1   0.58\n" } else { "" };
            fs::write(BATCH_LOG, format!("Number of degrees of freedom solved for: 14530\n{extra}")).unwrap();
        } else {
            fs::write(BATCH_LOG, "Meshing\n").unwrap();
        }
        thread::park_timeout(Duration::from_secs(8));
        fs::write("solved", "").unwrap();
    }

    fn invoke(folder: &Path, mode: &str) -> io::Result<command::Invocation> {
        let args = ["--ignored", "--exact", "runs::worker::size::tests::child", "--nocapture", "--skip", mode];
        Ok(command::Invocation {
            program: env::current_exe()?,
            args: args.into_iter().map(Into::into).collect(),
            #[cfg(unix)]
            folder: folder.canonicalize()?,
            #[cfg(windows)]
            folder: folder.into(),
        })
    }

    #[test]
    fn reads_the_last_error_after_the_child_exits() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let call = invoke(temp.path(), "fail")?;
        let error = probe(&call, "sweep", &[], Duration::from_secs(5), &Control::default()).unwrap_err();
        assert_eq!(error.to_string(), "The script stopped: Entity has no selection.");
        temp.close()
    }

    #[test]
    fn ends_at_first_size_and_reaps_on_timeout() -> io::Result<()> {
        let cancel = Control::default();
        let temp = tempfile::tempdir()?;
        let call = invoke(temp.path(), "marker")?;
        let result = probe(&call, "sweep", &[("gpu".into(), "off".into())], Duration::from_secs(5), &cancel)?;
        assert_eq!(result.unknowns, 14530);
        assert!(!result.solver_work);
        assert!(!temp.path().join("solved").exists());
        temp.close()?;

        let temp = tempfile::tempdir()?;
        let call = invoke(temp.path(), "late")?;
        let result = probe(&call, "sweep", &[], Duration::from_secs(5), &cancel)?;
        assert!(result.solver_work);
        temp.close()?;

        let temp = tempfile::tempdir()?;
        let call = invoke(temp.path(), "finished")?;
        assert!(probe(&call, "sweep", &[], Duration::from_secs(5), &cancel).is_err());
        temp.close()?;

        let temp = tempfile::tempdir()?;
        let call = invoke(temp.path(), "stall")?;
        let err = probe(&call, "sweep", &[], Duration::from_millis(200), &cancel).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(!temp.path().join("solved").exists());
        temp.close()
    }
}
