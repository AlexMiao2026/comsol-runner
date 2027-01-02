//! Python must join its children before it returns. Never let one keep writing during collection.
use super::{leader, signal};
use std::fs::File;
use std::io::{self, Write};
use std::time::{Duration, Instant};

/// Only the original parent has a child handle that pins the process group number.
pub(super) fn finish(pid: u32, mut output: &File) -> io::Result<()> {
    if !has_members(pid)? {
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match signal(pid, libc::SIGKILL) {
            Err(e) if e.raw_os_error() == Some(libc::ESRCH) => break,
            Err(e) if e.raw_os_error() == Some(libc::EPERM) && !has_members(pid)? => break,
            result => result?,
        }
        if !has_members(pid)? {
            break;
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "Python child processes are still running."));
        }
        std::thread::park_timeout(Duration::from_millis(10));
    }
    // The original log handle survives detachment. A recovering monitor must see the failure too.
    writeln!(output, "\nCOMSOLQ_UNFINISHED_CHILDREN")
}

pub(super) fn finish_detached(pid: u32, output: &File) -> io::Result<()> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::uninit();
    loop {
        // SAFETY: This is our direct child. WNOWAIT keeps it unreaped until group cleanup finishes.
        let result = unsafe { libc::waitid(libc::P_PID, pid, info.as_mut_ptr(), libc::WEXITED | libc::WNOWAIT) };
        if result == 0 {
            return finish(pid, output);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// A new parent cannot safely signal an unowned group after losing its leader.
pub(super) fn confirm_gone(pid: u32) -> io::Result<()> {
    match leader(pid) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
        Ok(_) => return Err(io::Error::other("Waiting for the Python worker to be reaped.")),
    }
    match signal(pid, 0) {
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(()),
        Err(error) => Err(error),
        Ok(()) if !has_members(pid)? => Ok(()),
        Ok(()) => Err(io::Error::other("Cannot confirm that all Python child processes exited.")),
    }
}

#[cfg(target_os = "macos")]
fn has_members(group: u32) -> io::Result<bool> {
    if signal(group, 0).is_err_and(|error| error.raw_os_error() == Some(libc::ESRCH)) {
        return Ok(false);
    }
    for pid in super::Run::group_pids(group)? {
        if pid == group as i32 {
            continue;
        }
        let info = match super::bsd_info(pid as u32) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        };
        if info.pbi_pgid == group && info.pbi_status != libc::SZOMB {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(target_os = "linux")]
fn has_members(group: u32) -> io::Result<bool> {
    // Once the leader exits, orphaned members no longer appear in its /proc children list.
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
        if pid == group {
            continue;
        }
        let stat = match std::fs::read(entry.path().join("stat")) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH) => {
                continue;
            }
            Err(error) => return Err(error),
        };
        let text = String::from_utf8_lossy(&stat);
        let Some((_, rest)) = text.rsplit_once(')') else { continue };
        let mut fields = rest.split_whitespace();
        if fields.next() != Some("Z") && fields.nth(1).and_then(|id| id.parse().ok()) == Some(group) {
            return Ok(true);
        }
    }
    Ok(false)
}
