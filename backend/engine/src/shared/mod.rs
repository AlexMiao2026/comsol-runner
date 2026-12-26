//! What the parts of the engine have in common.

pub mod database;
pub mod doors;
pub mod history;
pub mod log;
pub mod preparation;

#[cfg(test)]
pub mod example;

use std::env;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Milliseconds since 1970, as in the database.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64)
}

/// The same time for the pages, in seconds.
pub fn seconds(ms: i64) -> f64 {
    ms as f64 / 1000.0
}

/// Where the jobs run until the owner chooses another folder.
pub fn job_folder() -> PathBuf {
    if let Some(home) = env::var_os("COMSOLQ_HOME") {
        return PathBuf::from(home).join("jobs");
    }
    let data = Path::new("D:\\");
    let parent = if cfg!(windows) && data.is_dir() { data.into() } else { env::home_dir().unwrap_or_default() };
    parent.join("comsol-jobs")
}
