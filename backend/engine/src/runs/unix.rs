//! Each solver leads its own process group. A restarted engine cannot wait for another parent's child.
mod final_sample;
mod group;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::task::Poll;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct Identity {
    pub pid: u32,
    pub created: u64,
    pub job: String,
}

pub(super) struct Run {
    identity: Identity,
    child: Option<Child>,
    output: Option<File>,
    python: bool,
    final_sample: Option<super::Counters>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        if !self.python && matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        let output = self.output.take().filter(|_| self.python);
        // The monitor detached. Only this parent can reap its child, even if another monitor takes over.
        let result = std::thread::Builder::new().name("wait for detached worker".into()).spawn(move || {
            if let Some(log) = output
                && let Err(error) = group::finish_detached(child.id(), &log)
            {
                eprintln!("Cannot finish the detached Python process group. {error}");
            }
            if let Err(error) = child.wait() {
                eprintln!("Cannot wait for the detached worker. {error}");
            }
        });
        if let Err(error) = result {
            eprintln!("Cannot start a thread to wait for the detached worker. {error}");
        }
    }
}

struct Leader {
    created: u64,
    zombie: bool,
    frozen: bool,
    #[cfg(target_os = "macos")]
    flags: u32,
}

impl Run {
    pub fn start_with_cap(
        program: &Path,
        args: &[OsString],
        folder: &Path,
        output: &Path,
        job: &str,
        cap: Option<u64>,
        launched: &mut bool,
    ) -> io::Result<Self> {
        if cap.is_some() {
            return Err(no_cap());
        }
        let log = File::create_new(output)?;
        let mut child = Command::new(program)
            .args(args)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stderr(log.try_clone()?)
            .stdout(log.try_clone()?)
            .process_group(0)
            .spawn()?;
        *launched = true;
        let pid = child.id();
        let created = match leader(pid) {
            Ok(info) => info.created,
            Err(error) => {
                // This child is still ours and has not been reaped. Its PID cannot have been reused.
                let _ = signal(pid, libc::SIGKILL);
                let _ = child.wait();
                return Err(error);
            }
        };
        Ok(Self {
            identity: Identity { pid, created, job: job.into() },
            child: Some(child),
            output: Some(log),
            python: false,
            final_sample: None,
        })
    }

    pub(super) fn watch_python_group(mut self, python: bool) -> Self {
        self.python = python;
        if !python {
            self.output = None;
        }
        self
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub(super) fn start_measurement(call: &super::command::Invocation, output: &Path, _: u64) -> io::Result<Self> {
        // The measurement worker watches resident memory on systems without a job cap.
        Self::start_with_cap(&call.program, &call.args, &call.folder, output, "measure", None, &mut false)
    }

    /// Keep the leader unreaped until the whole group has been signalled. Its PID cannot be reused.
    pub(super) fn measurement_ended(&self) -> io::Result<bool> {
        Ok(self.measurement_leader()?.zombie)
    }

    fn measurement_leader(&self) -> io::Result<Leader> {
        let info = leader(self.identity.pid)?;
        if self.child.as_ref().map(Child::id) != Some(self.identity.pid) || self.identity.created != info.created {
            return Err(io::Error::other("The process does not match this measurement."));
        }
        Ok(info)
    }

    pub(super) fn stop_measurement(&mut self) -> io::Result<()> {
        let pid = self.child.as_ref().ok_or_else(|| io::Error::other("Missing measurement process."))?.id();
        match signal(pid, libc::SIGKILL) {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => (),
            // macOS can return EPERM once the last process in the group starts exiting.
            #[cfg(target_os = "macos")]
            Err(e) if e.raw_os_error() == Some(libc::EPERM) && self.only_exiting_leader()? => (),
            result => result?,
        }
        self.child.as_mut().unwrap().wait()?;
        self.child = None;
        Ok(())
    }

    pub fn recover(identity: &Identity) -> io::Result<Option<Self>> {
        let run = Self { identity: identity.clone(), child: None, output: None, python: false, final_sample: None };
        match run.verify() {
            Ok(_) => Ok(Some(run)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(super) fn recover_python(identity: &Identity) -> io::Result<Option<Self>> {
        match Self::recover(identity)? {
            Some(run) => Ok(Some(run.watch_python_group(true))),
            None => {
                group::confirm_gone(identity.pid)?;
                Ok(None)
            }
        }
    }

    fn verify(&self) -> io::Result<bool> {
        let info = leader(self.identity.pid)?;
        if self.identity.created != info.created {
            return Err(io::Error::other("The process does not match the saved run."));
        }
        if info.zombie {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(info.frozen)
    }

    pub fn poll(&mut self) -> io::Result<Poll<Option<u32>>> {
        if self.python
            && let Some(child) = &self.child
        {
            // Keep our leader unreaped while checking and signalling its group. Its PID cannot be reused.
            if !leader(child.id())?.zombie {
                return Ok(Poll::Pending);
            }
            group::finish(child.id(), self.output.as_ref().unwrap())?;
            return self.reap_python();
        }
        if let Some(child) = self.child.as_mut() {
            return Ok(match child.try_wait()? {
                None => Poll::Pending,
                Some(status) => Poll::Ready(status.code().map(|code| code as u32)),
            });
        }
        match self.verify() {
            Ok(_) => Ok(Poll::Pending),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if self.python {
                    group::confirm_gone(self.identity.pid)?;
                }
                Ok(Poll::Ready(None))
            }
            Err(e) => Err(e),
        }
    }

    pub fn terminate(&self) -> io::Result<()> {
        self.verify()?;
        signal(self.identity.pid, libc::SIGKILL)
    }

    pub fn cap(&self, _: u64) -> io::Result<()> {
        Err(no_cap())
    }

    pub fn frozen(&self) -> io::Result<bool> {
        self.verify()
    }

    pub fn freeze(&self, frozen: bool) -> io::Result<()> {
        self.verify()?;
        signal(self.identity.pid, if frozen { libc::SIGSTOP } else { libc::SIGCONT })
    }
}

fn no_cap() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "This system has no group memory cap.")
}

fn signal(pid: u32, kind: i32) -> io::Result<()> {
    if !(2..=i32::MAX as u32).contains(&pid) {
        return Err(io::Error::other("Invalid process group."));
    }
    // SAFETY: The caller verified the group leader. A negative PID addresses just its group.
    if unsafe { libc::kill(-(pid as i32), kind) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn bsd_info(pid: u32) -> io::Result<libc::proc_bsdinfo> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // Include zombies so a quick exit does not hide the leader before we read its last log lines.
    const INCLUDE_ZOMBIES: u64 = 1;
    // SAFETY: This flavor fills a proc_bsdinfo. Read it only if the kernel wrote the full structure.
    let bytes = unsafe {
        libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, INCLUDE_ZOMBIES, info.as_mut_ptr().cast(), size)
    };
    if bytes != size {
        let error = io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(libc::ESRCH) { io::ErrorKind::NotFound.into() } else { error });
    }
    // SAFETY: The size was checked above.
    Ok(unsafe { info.assume_init() })
}

#[cfg(target_os = "macos")]
fn leader(pid: u32) -> io::Result<Leader> {
    let info = bsd_info(pid)?;
    if info.pbi_pid != pid || info.pbi_pgid != pid {
        return Err(io::Error::other("The process is not the leader of the saved group."));
    }
    Ok(Leader {
        created: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
        zombie: info.pbi_status == libc::SZOMB,
        frozen: info.pbi_status == libc::SSTOP,
        flags: info.pbi_flags,
    })
}

#[cfg(target_os = "linux")]
fn leader(pid: u32) -> io::Result<Leader> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let invalid = || io::Error::other("Cannot verify the process group and start time.");
    // The command name in parentheses (field 2) can itself contain spaces and parentheses.
    let fields: Vec<_> = text.rsplit_once(')').ok_or_else(invalid)?.1.split_whitespace().collect();
    if fields.get(2).and_then(|s| s.parse().ok()) != Some(pid) {
        return Err(invalid());
    }
    let ticks = fields.get(19).and_then(|s| s.parse::<u64>().ok()).ok_or_else(invalid)?;
    Ok(Leader { created: ticks, zombie: fields[0] == "Z", frozen: fields[0] == "T" })
}

#[test]
fn a_detached_worker_is_reaped_without_waiting_for_other_children() -> io::Result<()> {
    use std::time::{Duration, Instant};

    let folder = tempfile::tempdir()?;
    let run = Run::start_with_cap(
        Path::new("/bin/sleep"),
        &["10".into()],
        folder.path(),
        &folder.path().join("worker.log"),
        "detached-worker",
        None,
        &mut false,
    )?;
    let saved = run.identity().clone();
    drop(run);
    let mut other = Command::new("/bin/sh").args(["-c", "exit 17"]).spawn()?;
    let mut recovered = Run::recover(&saved)?.expect("the worker is still running");
    recovered.terminate()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while recovered.poll()?.is_pending() || leader(saved.pid).is_ok() {
        assert!(Instant::now() < deadline, "the detached child was not reaped");
        std::thread::park_timeout(Duration::from_millis(5));
    }
    assert_eq!(other.wait()?.code(), Some(17));
    Ok(())
}
