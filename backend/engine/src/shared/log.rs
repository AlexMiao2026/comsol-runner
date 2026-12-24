//! The engine's own log, for the case that something is wrong with the engine itself.

use super::now;
use comsolq_shared::words;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub struct Log {
    path: PathBuf,
    stopped: Mutex<Option<String>>,
}

impl Log {
    pub fn of(home: &Path) -> Self {
        Self { path: home.join("engine.log"), stopped: Mutex::new(None) }
    }

    pub fn stopped_by(&self, who: &str) {
        *self.stopped.lock().unwrap() = Some(who.chars().take(120).collect());
    }

    pub fn finish(&self) {
        match self.stopped.lock().unwrap().take() {
            Some(name) => self.write(&format!("Stopped. Requested by {name}.")),
            None => self.write("Stopped."),
        }
    }

    /// Without its log the engine goes on.
    pub fn write(&self, line: &str) {
        if let Ok(info) = self.path.symlink_metadata() {
            if !info.is_file() {
                return;
            }
            if info.len() >= MAX_BYTES {
                let _ = fs::rename(&self.path, self.path.with_extension("log.1"));
            }
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let line = line.replace(char::is_control, " ");
            let _ = writeln!(file, "{} {line}", words::stamp(super::seconds(now())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_and_keeps_the_stop_request_on_one_line() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::of(home.path());
        for _ in 0..2 {
            fs::File::create(&log.path).unwrap().set_len(MAX_BYTES).unwrap();
            log.write("Started.");
        }
        log.stopped_by("test\nuser");
        log.finish();
        assert_eq!(fs::metadata(home.path().join("engine.log.1")).unwrap().len(), MAX_BYTES);
        let lines = fs::read_to_string(log.path).unwrap();
        assert_eq!(lines.lines().count(), 2);
        assert!(lines.ends_with("Stopped. Requested by test user.\n"));
    }
}
