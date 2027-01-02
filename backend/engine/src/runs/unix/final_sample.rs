//! Reap our Python child and read the kernel's counters in the same call.
use super::Run;
use crate::runs::Counters;
use std::io;
use std::mem::MaybeUninit;
use std::task::Poll;

impl Run {
    pub(super) fn reap_python(&mut self) -> io::Result<Poll<Option<u32>>> {
        let child = self.child.as_ref().ok_or_else(|| io::Error::other("Missing Python child."))?;
        let pid = child.id() as libc::pid_t;
        let mut status = 0;
        let mut usage = MaybeUninit::<libc::rusage>::uninit();
        // SAFETY: This positive PID still belongs to our unreaped child. Both outputs are writable.
        let result = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, usage.as_mut_ptr()) };
        if result == 0 {
            return Ok(Poll::Pending);
        }
        if result < 0 {
            let error = io::Error::last_os_error();
            return if error.kind() == io::ErrorKind::Interrupted { Ok(Poll::Pending) } else { Err(error) };
        }
        self.child = None;
        // SAFETY: wait4 returned the child PID and initialized the resource counters.
        let usage = unsafe { usage.assume_init() };
        let seconds = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1_000_000.;
        let peak = usage.ru_maxrss.max(0) as u64;
        // Darwin uses bytes. Linux reports the high-water mark in KiB.
        #[cfg(target_os = "linux")]
        let peak = peak.saturating_mul(1024);
        self.final_sample = Some(Counters {
            cpu: seconds(usage.ru_utime) + seconds(usage.ru_stime),
            memory: peak,
            ..Counters::default()
        });
        Ok(Poll::Ready(libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status) as u32)))
    }

    pub(in crate::runs) fn final_counters(&self) -> io::Result<Option<Counters>> {
        // After an engine restart this process is no longer the worker's parent.
        Ok(self.final_sample)
    }
}
