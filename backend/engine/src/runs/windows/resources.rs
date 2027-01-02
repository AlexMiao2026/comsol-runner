//! All controls target the job handle retained from launch or verified on reopen.
use super::{Run, accounting, check, own};
use crate::runs::Counters;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_MORE_DATA};
use windows_sys::Win32::System::JobObjects::{
    IsProcessInJob, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation,
    JobObjectReserved1Information as FREEZE, QueryInformationJobObject, SetInformationJobObject,
};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

const MB: usize = 1024 * 1024;

fn process_memory(process: &OwnedHandle) -> io::Result<PROCESS_MEMORY_COUNTERS_EX> {
    let mut info =
        PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: cb selects the extended counters. The process handle stays open throughout the call.
    check(unsafe { K32GetProcessMemoryInfo(process.as_raw_handle(), (&raw mut info).cast(), info.cb) })?;
    Ok(info)
}

fn limits(job: &OwnedHandle) -> io::Result<JOBOBJECT_EXTENDED_LIMIT_INFORMATION> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // SAFETY: The handle is live and its output matches the requested class.
    check(unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
            null_mut(),
        )
    })?;
    Ok(info)
}

pub(super) fn limit(job: &OwnedHandle, mb: u64) -> io::Result<()> {
    set_limit(job, mb, 0)
}

pub(super) fn measurement_limits(job: &OwnedHandle, mb: u64) -> io::Result<()> {
    set_limit(job, mb, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
}

/// JOB_OBJECT_LIMIT_JOB_MEMORY bounds committed bytes, independently of the working set.
fn set_limit(job: &OwnedHandle, mb: u64, flags: u32) -> io::Result<()> {
    let bytes = usize::try_from(mb)
        .ok()
        .and_then(|n| n.checked_mul(MB))
        .filter(|&n| n > 0)
        .ok_or_else(|| io::Error::other("Invalid memory cap."))?;
    let mut info = limits(job)?;
    let flags = flags | JOB_OBJECT_LIMIT_JOB_MEMORY;
    if info.BasicLimitInformation.LimitFlags & flags == flags && info.JobMemoryLimit == bytes {
        return Ok(());
    }
    info.BasicLimitInformation.LimitFlags |= flags;
    info.JobMemoryLimit = bytes;
    // SAFETY: The limits came from this job. Preserve existing flags.
    check(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    })
}

// Windows exposes this class as JobObjectReserved1 in the SDK. Check for support
// before changing it. A single job operation freezes current and new members together.
// Layout: https://ntdoc.m417z.com/jobobject_freeze_information
#[derive(Default)]
#[repr(C)]
struct FreezeInfo {
    flags: u32,
    freeze: u8,
    swap: u8,
    reserved: [u8; 2],
    wake_filter: [u32; 2],
}

impl Run {
    /// A verified solve recovered across an upgrade may still carry an old queue cap.
    pub(in crate::runs) fn clear_solve_cap(&self) -> io::Result<()> {
        let mut info = limits(&self.job)?;
        if info.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_JOB_MEMORY == 0 {
            return Ok(());
        }
        info.BasicLimitInformation.LimitFlags &= !JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.JobMemoryLimit = 0;
        // SAFETY: Preserve all unrelated settings on the same live job handle.
        check(unsafe {
            SetInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        })
    }

    pub(in crate::runs) fn cap(&self, mb: u64) -> io::Result<()> {
        limit(&self.job, mb)
    }

    pub(in crate::runs) fn frozen(&self) -> io::Result<bool> {
        let mut info = FreezeInfo::default();
        // SAFETY: This is the full native freeze structure for the retained job.
        check(unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                FREEZE,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        })?;
        Ok(info.freeze != 0)
    }

    pub(in crate::runs) fn freeze(&self, frozen: bool) -> io::Result<()> {
        if self.frozen()? == frozen {
            return Ok(());
        }
        // Request only a freeze change. Keep the wake filter and swap policy.
        let info = FreezeInfo { flags: 1, freeze: u8::from(frozen), ..Default::default() };
        // SAFETY: The query above checked this information class on the same job handle.
        check(unsafe {
            SetInformationJobObject(
                self.job.as_raw_handle(),
                FREEZE,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            )
        })?;
        if self.frozen()? != frozen {
            return Err(io::Error::other("The job did not change its frozen state."));
        }
        Ok(())
    }

    pub(in crate::runs) fn counters(&self) -> io::Result<Counters> {
        let times = accounting(&self.job)?;
        let limits = limits(&self.job)?;
        let mut memory = 0;
        let mut committed = 0;
        for pid in members(&self.job)? {
            // The PID may have been reused. Check membership on the same handle used for the reading.
            // SAFETY: A successful open gives us a new query-only handle.
            let process = match unsafe { own(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)) } {
                Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => continue,
                result => result?,
            };
            let mut member = 0;
            // SAFETY: Both query handles are live. The membership flag is writable.
            check(unsafe { IsProcessInJob(process.as_raw_handle(), self.job.as_raw_handle(), &mut member) })?;
            if member == 0 {
                continue;
            }
            let info = process_memory(&process)?;
            memory += info.WorkingSetSize as u64;
            committed += info.PrivateUsage as u64;
        }
        Ok(Counters {
            cpu: (times.TotalUserTime + times.TotalKernelTime) as f64 / 10_000_000.,
            memory,
            committed: Some(committed),
            peak_commit: Some(limits.PeakJobMemoryUsed as u64),
            cap_mb: (limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_JOB_MEMORY != 0)
                .then_some((limits.JobMemoryLimit / MB) as u64),
        })
    }

    pub(in crate::runs) fn final_counters(&self) -> io::Result<Option<Counters>> {
        // The empty job still owns its lifetime CPU and commit totals. The retained leader
        // handle supplies the peak working set, even if we missed every live sample.
        let mut counters = self.counters()?;
        counters.memory = process_memory(&self.process)?.PeakWorkingSetSize as u64;
        Ok(Some(counters))
    }

    pub(in crate::runs) fn awake(&self) -> io::Result<Awake> {
        // SAFETY: This changes just the worker thread's idle sleep request, restored on that thread.
        let prior = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        if prior == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Awake(prior))
    }
}

pub(in crate::runs) struct Awake(u32);

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: Restore this thread's previous request without changing power settings.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | self.0) };
    }
}

pub(super) fn members(job: &OwnedHandle) -> io::Result<Vec<u32>> {
    // Two DWORD counts, followed by pointer-sized PIDs. The list can grow between queries.
    const HEADER: usize = 8 / size_of::<usize>();
    let mut words = vec![0usize; HEADER + 8];
    loop {
        // SAFETY: The storage is pointer aligned and the byte count covers the entire writable buffer.
        let result = check(unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                words.as_mut_ptr().cast(),
                size_of_val(words.as_slice()) as u32,
                null_mut(),
            )
        });
        match result {
            Err(e) if e.raw_os_error() == Some(ERROR_MORE_DATA as i32) && words.len() < 1_048_576 => {
                words.resize(words.len() * 2, 0);
            }
            Err(e) => return Err(e),
            Ok(()) => {
                // SAFETY: The second DWORD is NumberOfProcessIdsInList and is in the initialized header.
                let count = unsafe { words.as_ptr().cast::<u32>().add(1).read() } as usize;
                let pids = words[HEADER..].get(..count).ok_or_else(|| io::Error::other("Invalid job member count."))?;
                return Ok(pids.iter().map(|&pid| pid as u32).collect());
            }
        }
    }
}
