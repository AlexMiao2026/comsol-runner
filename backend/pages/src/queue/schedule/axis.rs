//! Use integer milliseconds until the final conversion to plot coordinates.

use super::{Mark, Run, Schedule, slots};
use comsolq_shared::words;

const MINUTE: i64 = 60_000;
const DAY: i64 = 1_440 * MINUTE;
const MIN_WINDOW: i64 = 10;

#[derive(Debug)]
pub(crate) struct Axis {
    pixels: f64,
    /// Zero fits the loaded runs, otherwise a fixed width in milliseconds.
    width: i64,
    /// Zoom out can restore a chosen span even when it is wider than the history.
    span_width: i64,
    /// None follows the most recent run.
    center: Option<i64>,
    shown: Option<Window>,
    pub(super) slots: slots::Assignments,
}

impl Default for Axis {
    fn default() -> Self {
        Self {
            pixels: 1200.0,
            width: 0,
            span_width: 0,
            center: None,
            shown: None,
            slots: slots::Assignments::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Window {
    from: i64,
    until: i64,
    fit: i64,
    zoom_at: f64,
}

impl Axis {
    pub fn picked(&self, minutes: u32) -> bool {
        self.width == i64::from(minutes) * MINUTE
    }

    pub fn width(&mut self, pixels: f64) {
        if pixels.is_finite() && pixels > 0.0 {
            self.pixels = pixels;
        }
    }

    pub fn span(&mut self, minutes: u32) {
        self.width = i64::from(minutes) * MINUTE;
        self.span_width = self.width;
        self.live();
    }

    pub fn live(&mut self) {
        self.center = None;
    }

    pub fn pan(&mut self, forward: bool) {
        if self.width > 0
            && let Some(shown) = self.shown
        {
            self.center = Some(if forward { shown.until } else { shown.from });
        }
    }

    pub fn focus(&mut self, at: f64) {
        if let Some(shown) = self.shown
            && (0.0..=1.0).contains(&at)
        {
            self.center = Some(shown.from + (at * shown.width() as f64).round() as i64);
            self.width = (shown.width() / 4).max(MIN_WINDOW);
        }
    }

    pub fn zoom(&mut self, at: f64, inward: bool) {
        let Some(shown) = self.shown else { return };
        if !(0.0..=1.0).contains(&at) {
            return;
        }
        let old = shown.width();
        let limit = shown.fit.max(self.span_width);
        let width = if inward {
            ((old + 1) / 2).max(MIN_WINDOW)
        } else if old < limit {
            old.saturating_mul(2).min(limit)
        } else {
            return;
        };
        if width == old {
            return;
        }
        if !inward && width == limit && limit == shown.fit {
            self.span(0);
            return;
        }
        // The buttons keep following the newest run. Otherwise preserve the
        // time under the pointer, subject to the same bounds as pan and focus.
        if self.center.is_some() || at != shown.zoom_at {
            let shift = (at * (old - width) as f64).round() as i64;
            self.center = Some(shown.from + shift + width / 2);
        }
        self.width = width;
    }

    pub(super) fn layout<'a>(&mut self, mut runs: impl Iterator<Item = &'a Run<'a>>, now: i64) -> (Window, Schedule) {
        self.shown = None;
        let first = runs.next();
        let mut start = first.map_or(now, |r| r.start);
        let mut end = first.map_or(now, |r| r.end);
        let mut running = first.is_some_and(|r| r.look == super::Look::Running);
        for run in runs {
            start = start.min(run.start);
            end = end.max(run.end);
            running |= run.look == super::Look::Running;
        }
        // Leave room at both edges for point events and the clock, without shifting the
        // scale when an active run ends and the clock disappears.
        let margin = (48.0 / self.pixels).clamp(0.02, 0.2);
        let fit = ((end - start) as f64 / (1.0 - 2.0 * margin)).ceil() as i64;
        let fit = fit.max(MIN_WINDOW);
        let width = if self.width == 0 { fit } else { self.width };
        let pad = ((width as f64 * margin).round() as i64).max(1);
        let latest = end + pad - width;
        let earliest = (start - pad).min(latest);
        let from = self.center.map_or(latest, |center| (center - width / 2).clamp(earliest, latest));
        let zoom_at = if self.center.is_none() { (end - from) as f64 / width as f64 } else { 0.5 };
        let window = Window { from, until: from + width, fit, zoom_at };
        self.shown = Some(window);
        let show_now = running && (from..=window.until).contains(&now);
        let schedule = Schedule {
            now: window.at(now).clamp(0.0, 1.0),
            show_now,
            clock: if show_now { tick(now, width / 10) } else { String::new() },
            earlier: self.width > 0 && from > earliest,
            later: self.width > 0 && from < latest,
            zoom_at,
            can_zoom_in: width > MIN_WINDOW,
            can_zoom_out: width < fit.max(self.span_width),
            range: range(from, window.until, width < MINUTE),
            marks: window.marks(self.pixels, now, show_now),
            ..Schedule::default()
        };
        (window, schedule)
    }
}

impl Window {
    fn width(self) -> i64 {
        self.until - self.from
    }

    fn at(self, time: i64) -> f64 {
        (time - self.from) as f64 / self.width() as f64
    }

    pub(super) fn clip(self, start: i64, end: i64) -> Option<(f64, f64)> {
        if start == end {
            return (self.from..self.until).contains(&start).then(|| (self.at(start), 0.0));
        }
        if end <= self.from || start >= self.until {
            return None;
        }
        let left = self.at(start.max(self.from));
        Some((left, self.at(end.min(self.until)) - left))
    }

    fn marks(self, pixels: f64, now: i64, show_now: bool) -> Vec<Mark> {
        let count = ((pixels / 100.0) as i64).clamp(2, 200);
        let target = self.width() / count;
        let every = [
            1,
            2,
            5,
            10,
            20,
            50,
            100,
            200,
            500,
            1_000,
            2_000,
            5_000,
            10_000,
            15_000,
            30_000,
            MINUTE,
            2 * MINUTE,
            5 * MINUTE,
            10 * MINUTE,
            15 * MINUTE,
            30 * MINUTE,
            60 * MINUTE,
            120 * MINUTE,
            180 * MINUTE,
            360 * MINUTE,
            720 * MINUTE,
            DAY,
        ]
        .into_iter()
        .find(|&step| step >= target)
        .unwrap_or_else(|| (target / DAY + 1) * DAY);
        let midnight = milliseconds_at_midnight(self.from);
        let first = self.from + (midnight - self.from).rem_euclid(every);
        (first..self.until)
            .step_by(every as usize)
            .map(|time| {
                let at = self.at(time);
                let distance = (at - self.at(now)).abs() * pixels;
                let room = at.min(1.0 - at) * pixels >= 44.0 && (!show_now || distance >= 96.0);
                Mark { at, text: if room { tick(time, every) } else { String::new() }, gone: time < now }
            })
            .collect()
    }
}

fn milliseconds_at_midnight(ms: i64) -> i64 {
    super::milliseconds(words::midnight(ms.div_euclid(1000) as f64))
}

fn stamp(ms: i64, precise: bool) -> String {
    let mut text = words::stamp(ms.div_euclid(1000) as f64);
    if precise {
        text.push_str(&format!(".{:03}", ms.rem_euclid(1000)));
    }
    text
}

fn tick(ms: i64, every: i64) -> String {
    let stamp = stamp(ms, every < 1000);
    if every >= DAY {
        stamp[..10].into()
    } else if every >= MINUTE {
        stamp[11..16].into()
    } else {
        stamp[11..].into()
    }
}

pub(super) fn range(start: i64, end: i64, precise: bool) -> String {
    let from = stamp(start, precise);
    let to = stamp(end, precise);
    let right = if from[..10] == to[..10] { &to[11..] } else { &to };
    format!("{from} – {right}")
}
