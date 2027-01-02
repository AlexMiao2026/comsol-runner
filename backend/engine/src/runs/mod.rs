pub mod command;
pub mod logs;
pub mod outputs;
pub mod python;
pub mod transfer;
pub mod worker;

/// Cumulative CPU seconds and current memory for the managed process group.
#[derive(Clone, Copy, Default)]
struct Counters {
    cpu: f64,
    memory: u64,
    committed: Option<u64>,
    peak_commit: Option<u64>,
    cap_mb: Option<u64>,
}

#[cfg(unix)]
#[expect(unsafe_code, reason = "Exact process identity and group signals need the operating system")]
mod unix;

#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows job objects and process creation with a list of handles require Win32")]
pub mod windows;
