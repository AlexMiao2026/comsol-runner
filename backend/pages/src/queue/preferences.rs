//! Keep timeline settings between windows. Each window starts at Now with its own time axis width.

use super::{Choice, Lane, Memory, SPANS, Span};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const FILE: &str = "timeline-view.json";
const MAX_LANES: usize = 64;
const MAX_ID_BYTES: usize = 256;
const MIN_HEIGHT: u32 = 100;
const MAX_HEIGHT: u32 = 8192;

/// Plot height in pixels, excluding the RAM strip and separator.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct LaneHeight {
    /// The lane ID, including for computers found only in history.
    pub machine: String,
    pub pixels: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct LaneHeights(BTreeMap<String, u32>);

impl LaneHeights {
    fn set(&mut self, machine: String, pixels: u32) {
        if machine.len() <= MAX_ID_BYTES
            && !machine.trim().is_empty()
            && !machine.contains(char::is_control)
            && (self.0.len() < MAX_LANES || self.0.contains_key(&machine))
        {
            self.0.insert(machine, pixels.clamp(MIN_HEIGHT, MAX_HEIGHT));
        }
    }

    pub(super) fn resize(&mut self, heights: Vec<LaneHeight>) {
        if heights.is_empty() {
            self.0.clear();
        }
        for LaneHeight { machine, pixels } in heights {
            self.set(machine, pixels);
        }
    }

    pub(super) fn apply(&self, lane: &mut Lane) {
        lane.min_height = lane.rows.saturating_mul(26).max(MIN_HEIGHT);
        let summary = lane.meters.last().map_or(104, |meter| meter.min_height);
        lane.default_height = lane.rows.saturating_mul(34).max(summary);
        lane.plot_height = self.0.get(&lane.id).copied().unwrap_or(lane.default_height).max(lane.min_height);
    }
}

impl<'de> Deserialize<'de> for LaneHeights {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A bad height should not discard the time scale or the other computers' heights.
        let mut heights = Self::default();
        if let serde_json::Value::Object(entries) = serde_json::Value::deserialize(deserializer)? {
            for (machine, value) in entries {
                if let Ok(pixels) = u32::deserialize(value) {
                    heights.set(machine, pixels);
                }
            }
        }
        Ok(heights)
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) struct TimelineView {
    pub width_ms: i64,
    pub span_ms: i64,
    pub compress_idle: bool,
    #[serde(default)]
    pub show_ram: bool,
    #[serde(default)]
    pub hide_next: bool,
    // Heights saved for the former per-core grid do not fit job rows.
    #[serde(default, rename = "job_heights")]
    pub(super) lane_heights: LaneHeights,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self {
            width_ms: 900_000,
            span_ms: 900_000,
            compress_idle: false,
            show_ram: false,
            hide_next: false,
            lane_heights: LaneHeights::default(),
        }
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
        let width = self.axis.preferences().width_ms;
        let custom_span = if SPANS.iter().any(|&(min, _)| self.axis.picked(min)) {
            String::new()
        } else if width == 0 {
            "All history".into()
        } else {
            super::timeline::duration(width)
        };
        TimelineOptions {
            show_ram: self.show_ram,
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
            // Allow for escaped IDs in a full set of saved heights.
            .and_then(|file| serde_json::from_reader(BufReader::new(file.take(64 * 1024))).ok())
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_views_and_invalid_heights_keep_the_saved_time_scale() {
        let mut saved = json!({"width_ms": 3600000, "span_ms": 3600000, "compress_idle": true, "hide_next": true});
        let old: TimelineView = serde_json::from_value(saved.clone()).unwrap();
        assert!(old.lane_heights.0.is_empty());
        assert!(old.hide_next && old.compress_idle && old.width_ms == 3600000);
        saved["job_heights"] = json!({"win": 1, "mac": 999999, "bad": "x", "": 90, "x".repeat(MAX_ID_BYTES + 1): 90});
        let loaded: TimelineView = serde_json::from_value(saved).unwrap();
        assert!(loaded.hide_next && loaded.compress_idle && loaded.width_ms == 3600000);
        assert_eq!(loaded.lane_heights.0, BTreeMap::from([("win".into(), MIN_HEIGHT), ("mac".into(), MAX_HEIGHT)]));
    }
}
