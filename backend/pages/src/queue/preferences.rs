//! Keep the time scale between windows. Each window starts at Now with its own pixels and slots.

use super::{Choice, Memory, SPANS, Span};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const FILE: &str = "timeline-view.json";

#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) struct TimelineView {
    pub width_ms: i64,
    pub span_ms: i64,
    pub compress_idle: bool,
    #[serde(default)]
    pub hide_ram: bool,
    #[serde(default)]
    pub hide_next: bool,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self { width_ms: 900_000, span_ms: 900_000, compress_idle: false, hide_ram: false, hide_next: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct TimelineOptions {
    pub show_ram: bool,
    pub show_next: bool,
    pub compress_idle: bool,
    pub spans: Vec<Span>,
    pub custom_span: String,
}

impl Memory {
    pub fn span_choice(&self, minutes: u32, name: &str) -> Span {
        Span { minutes, choice: Choice { name: name.into(), picked: self.axis.picked(minutes) } }
    }

    pub(crate) fn options(&self) -> TimelineOptions {
        let width = self.timeline_view().width_ms;
        let custom_span = if SPANS.iter().any(|&(min, _)| self.axis.picked(min)) {
            String::new()
        } else if width == 0 {
            "All history".into()
        } else {
            super::timeline::duration(width)
        };
        TimelineOptions {
            show_ram: !self.hide_ram,
            show_next: !self.hide_next,
            compress_idle: self.axis.compress_idle,
            spans: SPANS.map(|(minutes, name)| self.span_choice(minutes, name)).into(),
            custom_span,
        }
    }
}

impl TimelineView {
    pub(super) fn load(home: &Path) -> Self {
        File::open(home.join(FILE))
            .ok()
            .and_then(|file| serde_json::from_reader(BufReader::new(file.take(4096))).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, home: &Path) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let bytes = serde_json::to_vec(self)?;
        let (path, mut file) = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = home.join(format!(".timeline-view-{}-{id}.tmp", std::process::id()));
            match File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        };
        let written = file.write_all(&bytes);
        drop(file);
        let result = written.and_then(|()| fs::rename(&path, home.join(FILE)));
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }
}
