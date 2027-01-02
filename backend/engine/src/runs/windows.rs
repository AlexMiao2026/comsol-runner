//! A named job groups a run and its children. Closing the engine leaves the whole group running.

mod resources;

use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, FILETIME, GetLastError, HANDLE,
    HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
    OpenJobObjectW, QueryInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::SystemServices::{JOB_OBJECT_QUERY, JOB_OBJECT_SET_ATTRIBUTES, JOB_OBJECT_TERMINATE};
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, GetProcessTimes, INFINITE, InitializeProcThreadAttributeList,
    OpenProcess, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// Watch the two top-level logs. A fast frequency can finish between ordinary progress samples.
pub(super) struct LogChanges(HANDLE);

impl LogChanges {
    pub(super) fn new(folder: &Path) -> io::Result<Self> {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
            FindFirstChangeNotificationW,
        };
        let path = wide(folder)?;
        let filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        // SAFETY: The folder name is terminated. A successful call returns our notification handle.
        let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, filter) };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    pub(super) fn wait(&self, timeout: Duration) -> io::Result<()> {
        use windows_sys::Win32::Storage::FileSystem::FindNextChangeNotification;
        // SAFETY: This worker owns the live notification. Rearm before reading the logs.
        unsafe {
            match WaitForSingleObject(self.0, timeout.as_millis().min(100) as u32) {
                WAIT_TIMEOUT => Ok(()),
                WAIT_OBJECT_0 => check(FindNextChangeNotification(self.0)),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}

impl Drop for LogChanges {
    fn drop(&mut self) {
        use windows_sys::Win32::Storage::FileSystem::FindCloseChangeNotification;
        // SAFETY: This handle was returned by FindFirstChangeNotificationW and is still ours.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}

pub(super) fn commit_mb() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut info = PERFORMANCE_INFORMATION::default();
    // SAFETY: The size and writable output describe the same structure.
    check(unsafe { K32GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) }).ok()?;
    let mb = |pages: usize| (pages as u64).checked_mul(info.PageSize as u64).map(|bytes| bytes / (1024 * 1024));
    Some((mb(info.CommitLimit.saturating_sub(info.CommitTotal))?, mb(info.CommitLimit)?))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    pub pid: u32,
    /// Windows FILETIME, in 100 ns steps since the start of 1601.
    pub created: u64,
    pub job: String,
}

pub struct Run {
    identity: Identity,
    process: OwnedHandle,
    job: OwnedHandle,
}

impl Run {
    /// Both output streams go to a new file. Only this run may use the job name.
    pub fn start(program: &Path, args: &[OsString], folder: &Path, output: &Path, job_name: &str) -> io::Result<Self> {
        Self::start_with_cap(program, args, folder, output, job_name, None, &mut false)
    }

    pub(super) fn start_with_cap(
        program: &Path,
        args: &[OsString],
        folder: &Path,
        output: &Path,
        job_name: &str,
        cap: Option<u64>,
        launched: &mut bool,
    ) -> io::Result<Self> {
        Self::start_group(job_name, cap, launched, |job, pin| {
            launch(program, args, folder, output, job, Some(pin), CREATE_NO_WINDOW)
        })
    }

    #[cfg(test)]
    pub(super) fn start_without_console(
        program: &Path,
        args: &[OsString],
        folder: &Path,
        output: &Path,
        job_name: &str,
    ) -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::DETACHED_PROCESS;
        // The incomplete-journal fixture needs exactly one member. A hidden console can add conhost.exe.
        Self::start_group(job_name, None, &mut false, |job, pin| {
            launch(program, args, folder, output, job, Some(pin), DETACHED_PROCESS)
        })
    }

    fn start_group(
        job_name: &str,
        cap: Option<u64>,
        launched: &mut bool,
        spawn: impl FnOnce(&OwnedHandle, &OwnedHandle) -> io::Result<(u32, OwnedHandle)>,
    ) -> io::Result<Self> {
        let name = wide(job_name)?;
        if job_name.is_empty() {
            return Err(io::Error::other("The job needs a name."));
        }
        // SAFETY: The name is terminated. A successful call gives us one handle to close, even on a collision.
        let job = unsafe {
            let job = own(CreateJobObjectW(null(), name.as_ptr()))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            job
        };
        if let Some(mb) = cap {
            resources::limit(&job, mb)?;
        }
        // The child holds the name open across restarts. It only needs query access.
        // SAFETY: The job and its name are still live. The new handle is ours.
        let pin = unsafe { own(OpenJobObjectW(JOB_OBJECT_QUERY, 1, name.as_ptr()))? };
        let (pid, process) = spawn(&job, &pin)?;
        *launched = true;
        let created = creation_time(&process)?;
        Ok(Self { identity: Identity { pid, created, job: job_name.into() }, process, job })
    }

    /// Measurements have no recovery journal. Keep the only job handle here so even an
    /// abrupt engine exit ends the group. The cap is in force before the first instruction.
    pub(super) fn start_measurement(call: &super::command::Invocation, output: &Path, mb: u64) -> io::Result<Self> {
        // SAFETY: An unnamed job with default security. Only this process owns the handle.
        let job = unsafe { own(CreateJobObjectW(null(), null()))? };
        resources::measurement_limits(&job, mb)?;
        let (pid, process) = launch(&call.program, &call.args, &call.folder, output, &job, None, CREATE_NO_WINDOW)?;
        let created = creation_time(&process)?;
        Ok(Self { identity: Identity { pid, created, job: String::new() }, process, job })
    }

    pub fn reopen(identity: &Identity) -> io::Result<Self> {
        Self::recover(identity)?.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub(super) fn recover(identity: &Identity) -> io::Result<Option<Self>> {
        let Some(job) = open_job(&identity.job)? else {
            // A Local job from a different login session may be invisible here.
            if still_running(identity)? {
                return Err(io::Error::other("The saved process is running but its Windows job is unavailable."));
            }
            return Ok(None);
        };
        let run = Self::member(job, &identity.job, identity.pid)?;
        if run.identity.created != identity.created {
            return Err(io::Error::other("The process does not match the saved run."));
        }
        Ok(run.poll()?.is_pending().then_some(run))
    }

    /// With no saved identity, even a single surviving descendant could be the wrong process.
    pub(super) fn discover(group: &str, journal_created: u64) -> io::Result<Self> {
        let unknown = || io::Error::other("Cannot identify the original process in the saved Windows job.");
        let job = open_job(group)?.ok_or_else(unknown)?;
        let pids = resources::members(&job)?;
        let [pid] = pids.as_slice() else { return Err(unknown()) };
        if accounting(&job)?.TotalProcesses != 1 || *pid < 2 || journal_created == 0 {
            return Err(unknown());
        }
        let run = Self::member(job, group, *pid)?;
        if run.identity.created < journal_created || run.poll()?.is_ready() {
            return Err(unknown());
        }
        Ok(run)
    }

    fn member(job: OwnedHandle, group: &str, pid: u32) -> io::Result<Self> {
        // Keep both handles through the checks and the wait. A PID can be reused.
        let process = open_process(pid)?;
        let mut member = 0;
        // SAFETY: Both handles are live and the output is a writable BOOL.
        check(unsafe { IsProcessInJob(process.as_raw_handle(), job.as_raw_handle(), &mut member) })?;
        if member == 0 {
            return Err(io::Error::other("The process is outside the saved Windows job."));
        }
        let created = creation_time(&process)?;
        Ok(Self { identity: Identity { pid, created, job: group.into() }, process, job })
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// None means the process was still running when the time was up.
    pub fn wait(&self, timeout: Duration) -> io::Result<Option<u32>> {
        let ms = timeout.as_nanos().div_ceil(1_000_000);
        if ms >= INFINITE.into() {
            return Err(io::Error::other("The wait is too long for Windows."));
        }
        let handle = self.process.as_raw_handle();
        // SAFETY: We hold the process open for the whole wait and the exit code query.
        unsafe {
            match WaitForSingleObject(handle, ms as u32) {
                WAIT_TIMEOUT => Ok(None),
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    check(GetExitCodeProcess(handle, &mut code))?;
                    Ok(Some(code))
                }
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    pub fn terminate(&self) -> io::Result<()> {
        end_job(&self.job)
    }

    pub(super) fn measurement_ended(&self) -> io::Result<bool> {
        Ok(self.poll()?.is_ready())
    }

    pub(super) fn stop_measurement(&self) -> io::Result<()> {
        self.terminate()?;
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !self.measurement_ended()? {
            if std::time::Instant::now() >= until {
                return Err(io::Error::other("Windows did not confirm the measurement ended."));
            }
            std::thread::park_timeout(Duration::from_millis(5));
        }
        Ok(())
    }

    pub(super) fn poll(&self) -> io::Result<std::task::Poll<Option<u32>>> {
        use std::task::Poll;
        match self.wait(Duration::ZERO)? {
            Some(code) if empty(&self.job)? => Ok(Poll::Ready(Some(code))),
            _ => Ok(Poll::Pending),
        }
    }
}

fn open_process(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: A successful open gives us a new handle with query and wait access only.
    unsafe { own(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid)) }
}

fn still_running(identity: &Identity) -> io::Result<bool> {
    let process = match open_process(identity.pid) {
        Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => return Ok(false),
        result => result?,
    };
    if creation_time(&process)? != identity.created {
        return Ok(false);
    }
    // SAFETY: This is the same process handle used to verify the saved creation time.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
        WAIT_TIMEOUT => Ok(true),
        WAIT_OBJECT_0 => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

fn open_job(group: &str) -> io::Result<Option<OwnedHandle>> {
    let name = wide(group)?;
    let access = JOB_OBJECT_QUERY | JOB_OBJECT_TERMINATE | JOB_OBJECT_SET_ATTRIBUTES;
    // SAFETY: The terminated name stays live and the returned handle is ours.
    let job = match unsafe { own(OpenJobObjectW(access, 0, name.as_ptr())) } {
        Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => return Ok(None),
        result => result?,
    };
    Ok((!empty(&job)?).then_some(job))
}

fn empty(job: &OwnedHandle) -> io::Result<bool> {
    Ok(accounting(job)?.ActiveProcesses == 0)
}

fn accounting(job: &OwnedHandle) -> io::Result<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION> {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: We own the query handle and the buffer matches the requested accounting class.
    check(unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
            null_mut(),
        )
    })?;
    Ok(info)
}

fn end_job(job: &OwnedHandle) -> io::Result<()> {
    // SAFETY: The handle belongs to the job that we created or verified.
    check(unsafe { TerminateJobObject(job.as_raw_handle(), 1) })
}

fn creation_time(process: &OwnedHandle) -> io::Result<u64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The process stays open and the four output values are separate and writable.
    check(unsafe { GetProcessTimes(process.as_raw_handle(), &mut created, &mut exited, &mut kernel, &mut user) })?;
    Ok((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

fn launch(
    program: &Path,
    args: &[OsString],
    folder: &Path,
    output: &Path,
    job: &OwnedHandle,
    pin: Option<&OwnedHandle>,
    console: u32,
) -> io::Result<(u32, OwnedHandle)> {
    let executable = wide(program)?;
    let folder = wide(folder)?;
    let mut line = command_line(program, args)?;
    let input = File::open("NUL")?;
    let output = File::create_new(output)?;
    let stdin = input.as_raw_handle();
    let log = output.as_raw_handle();
    for file in [stdin, log] {
        // SAFETY: Only these two private files are marked for inheritance. Both close on return.
        check(unsafe { SetHandleInformation(file, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    }

    // Assign the job before the first instruction, so even a child started immediately is in it.
    let jobs = [job.as_raw_handle()];
    let mut inherit = vec![stdin, log];
    if let Some(pin) = pin {
        inherit.push(pin.as_raw_handle());
    }
    let mut attributes = Attributes::new()?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = stdin;
    startup.StartupInfo.hStdOutput = log;
    startup.StartupInfo.hStdError = log;
    startup.lpAttributeList = attributes.0.as_mut_ptr().cast();
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: Both handle arrays and all handles outlive the attribute list. The strings are terminated,
    // the command line is writable, and the extended startup flag matches the size of the structure.
    unsafe {
        for (key, list) in
            [(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice()), (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherit.as_slice())]
        {
            check(UpdateProcThreadAttribute(
                startup.lpAttributeList,
                0,
                key as usize,
                list.as_ptr().cast(),
                size_of_val(list),
                null_mut(),
                null(),
            ))?;
        }
        check(CreateProcessW(
            executable.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | console | CREATE_NEW_PROCESS_GROUP,
            null(),
            folder.as_ptr(),
            (&raw const startup).cast(),
            &mut info,
        ))?;
        // A successful launch returns two owned handles. We only need the process.
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok((info.dwProcessId, OwnedHandle::from_raw_handle(info.hProcess)))
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: A null buffer asks for the size. The second call gets that much space, aligned for pointers.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
            if bytes == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            check(InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 2, 0, &mut bytes))?;
            Ok(Self(storage))
        }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: The list was initialized in this allocation and has not moved.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

fn check(success: i32) -> io::Result<()> {
    if success == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// The caller must pass a newly owned handle that closes with CloseHandle, or null on failure.
unsafe fn own(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The caller transfers ownership.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn wide(value: impl AsRef<OsStr>) -> io::Result<Vec<u16>> {
    let mut text: Vec<_> = value.as_ref().encode_wide().collect();
    if text.contains(&0) {
        return Err(io::Error::other("A Windows string contains a null character."));
    }
    text.push(0);
    Ok(text)
}

fn command_line(program: &Path, args: &[OsString]) -> io::Result<Vec<u16>> {
    let mut line = OsString::from("\"");
    line.push(program);
    line.push("\"");
    let mut line: Vec<_> = line.encode_wide().collect();
    const SLASH: u16 = b'\\' as u16;
    const QUOTE: u16 = b'"' as u16;
    for arg in args {
        line.extend([b' ' as u16, QUOTE]);
        let mut slashes = 0;
        for unit in arg.encode_wide() {
            if unit == 0 {
                return Err(io::Error::other("An argument contains a null character."));
            }
            // The Windows C runtime treats backslashes specially only before a quote, including the final one.
            if unit == QUOTE {
                line.extend(std::iter::repeat_n(SLASH, slashes + 1));
            }
            line.push(unit);
            slashes = if unit == SLASH { slashes + 1 } else { 0 };
        }
        line.extend(std::iter::repeat_n(SLASH, slashes));
        line.push(QUOTE);
    }
    line.push(0);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process, thread};

    const ARGUMENT: &str = "a folder\\with \"quotes\"\\";
    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    #[ignore = "started by the lifecycle test"]
    fn child() {
        assert!(env::args_os().any(|arg| arg == ARGUMENT));
        if let Some(event) = env::args().find(|s| s.starts_with("ready-")) {
            if env::args_os().any(|arg| arg == "descendant") {
                let data = vec![7u8; 16 * 1024 * 1024];
                let ready = ready_event(&event).unwrap();
                // SAFETY: This test owns the event handle.
                check(unsafe { windows_sys::Win32::System::Threading::SetEvent(ready.as_raw_handle()) }).unwrap();
                thread::park_timeout(Duration::from_secs(15));
                std::hint::black_box(data);
            } else {
                let status = process::Command::new(env::current_exe().unwrap())
                    .args(env::args().skip(1))
                    .args(["--skip", "descendant"])
                    .status()
                    .unwrap();
                assert!(status.success());
            }
            return;
        }
        println!("standard output");
        eprintln!("standard error");
        if env::args_os().any(|arg| arg == "hold") {
            // Even if the test fails, no child stays around indefinitely.
            thread::park_timeout(Duration::from_secs(20));
        }
    }

    fn ready_event(name: &str) -> io::Result<OwnedHandle> {
        use windows_sys::Win32::System::Threading::CreateEventW;
        let name = wide(name)?;
        // SAFETY: The terminated name stays alive through the call. A successful open gives us one handle.
        unsafe { own(CreateEventW(null(), 1, 0, name.as_ptr())) }
    }

    #[test]
    fn measurement_has_a_hard_cap_and_ends_on_last_close() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let event = format!("ready-measure-{}", process::id());
        let ready = ready_event(&event)?;
        let args = ["--ignored", "--exact", "runs::windows::tests::child", "--skip", ARGUMENT, "--skip", &event];
        let call = crate::runs::command::Invocation {
            program: env::current_exe()?,
            args: args.into_iter().map(OsString::from).collect(),
            folder: folder.path().into(),
        };
        let run = Run::start_measurement(&call, &folder.path().join("family.log"), 4096)?;
        // SAFETY: The descendant signals our event after allocating its memory.
        assert_eq!(unsafe { WaitForSingleObject(ready.as_raw_handle(), 5000) }, WAIT_OBJECT_0);
        let counters = run.counters()?;
        assert_eq!(counters.cap_mb, Some(4096));
        assert!(counters.memory >= 16 * 1024 * 1024);
        let Run { process, job, .. } = run;
        drop(job);
        // SAFETY: Keep the process handle to verify that closing only the job ended it.
        assert_eq!(unsafe { WaitForSingleObject(process.as_raw_handle(), 5000) }, WAIT_OBJECT_0);
        folder.close()
    }

    #[test]
    fn job_limits_and_freeze_cover_descendants_after_restart() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let group = format!("comsolq-family-{}", process::id());
        let event = format!("ready-{group}");
        let ready = ready_event(&event)?;
        let args = ["--ignored", "--exact", "runs::windows::tests::child", "--skip", ARGUMENT, "--skip", &event];
        let child = Run::start_with_cap(
            &env::current_exe()?,
            &args.map(OsString::from),
            folder.path(),
            &folder.path().join("family.log"),
            &group,
            Some(256),
            &mut false,
        )?;
        // SAFETY: Only our descendant signals the event, after committing its test data.
        assert_eq!(unsafe { WaitForSingleObject(ready.as_raw_handle(), 5000) }, WAIT_OBJECT_0);
        let id = child.identity().clone();
        let reading = child.counters()?;
        assert_eq!(reading.cap_mb, Some(256));
        assert!(reading.memory >= 16 * 1024 * 1024);
        assert!(reading.committed.unwrap() >= 16 * 1024 * 1024);
        assert!(child.cap(0).is_err());
        assert!(child.cap(u64::MAX).is_err());
        assert!(commit_mb().is_some_and(|(free, total)| free <= total && total > 0));
        struct Cleanup(Run);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.terminate();
                let _ = self.0.wait(TIMEOUT);
            }
        }
        let guard = Cleanup(child);
        guard.0.freeze(true)?;
        let found = Run::reopen(&id)?;
        assert!(found.frozen()?);
        assert_eq!(found.counters()?.cap_mb, Some(256));
        found.cap(384)?;
        assert_eq!(found.counters()?.cap_mb, Some(384));
        found.clear_solve_cap()?;
        assert_eq!(found.counters()?.cap_mb, None);
        assert!(found.frozen()?);
        found.freeze(true)?;
        found.freeze(false)?;
        assert!(!found.frozen()?);
        Ok(())
    }

    #[test]
    fn reopen_only_the_live_run_and_end_only_its_job() -> io::Result<()> {
        let name = format!("comsolq-run-{}", process::id());
        let folder = env::temp_dir().join(&name);
        fs::create_dir(&folder)?;
        let start = |job: &str, log: &str, mode: &str| {
            let args = [
                "--ignored",
                "--exact",
                "runs::windows::tests::child",
                "--nocapture",
                "--skip",
                ARGUMENT,
                "--skip",
                mode,
            ];
            Run::start(&env::current_exe()?, &args.map(OsString::from), &folder, &folder.join(log), job)
        };
        let first = start(&name, "first.log", "hold")?;
        let saved = first.identity().clone();
        drop(first);
        let found = Run::reopen(&saved)?;
        assert_eq!(found.identity(), &saved);
        assert_eq!(found.wait(Duration::ZERO)?, None);
        assert!(matches!(start(&name, "unused.log", "exit"), Err(e) if e.kind() == io::ErrorKind::AlreadyExists));

        let other = start(&format!("{name}-other"), "other.log", "hold")?;
        assert!(Run::reopen(&Identity { created: saved.created + 1, ..saved.clone() }).is_err());
        assert!(Run::reopen(&Identity { job: other.identity().job.clone(), ..saved.clone() }).is_err());
        found.terminate()?;
        assert_eq!(found.wait(TIMEOUT)?, Some(1));
        assert!(Run::reopen(&saved).is_err());
        assert_eq!(other.wait(Duration::ZERO)?, None);
        other.terminate()?;
        assert_eq!(other.wait(TIMEOUT)?, Some(1));

        let normal = start(&format!("{name}-normal"), "normal.log", "exit")?;
        assert_eq!(normal.wait(TIMEOUT)?, Some(0));
        let text = fs::read_to_string(folder.join("normal.log"))?;
        assert!(text.contains("standard output") && text.contains("standard error"));
        for log in ["first.log", "other.log", "normal.log"] {
            fs::remove_file(folder.join(log))?;
        }
        fs::remove_dir(folder)
    }
}
