//! Keep a real timestamp under the pointer when the visible scale changes.

use super::{
    Gap, Mark, Schedule,
    scale::{MIN_WINDOW, Scale},
    slots, timeline,
};
use crate::queue::preferences::TimelineView;
use comsolq_shared::words;

const MINUTE: i64 = 60_000;
const DAY: i64 = 1_440 * MINUTE;

#[derive(Debug)]
pub(crate) struct Axis {
    pixels: f64,
    /// Zero fits the loaded runs, otherwise a fixed width in milliseconds.
    width: i64,
    /// Zoom out can restore a chosen span even when it is wider than the history.
    span_width: i64,
    /// A timestamp and its position across history. None follows Now.
    anchor: Option<(i64, f64)>,
    grab: Option<Grab>,
    pub compress_idle: bool,
    shown: Option<Window>,
    pub(super) slots: slots::Assignments,
}

impl Default for Axis {
    fn default() -> Self {
        Self {
            pixels: 1200.0,
            width: 0,
            span_width: 0,
            anchor: None,
            grab: None,
            compress_idle: false,
            shown: None,
            slots: slots::Assignments::default(),
        }
    }
}

#[derive(Debug)]
struct Grab {
    time: i64,
    at: f64,
    from_live: bool,
}

#[derive(Debug)]
pub(super) struct Window {
    scale: Scale,
    origin: f64,
    width: f64,
    limit: f64,
    /// An instant at Now must stay exactly on the edge even after fractional bands.
    live_edge: Option<i64>,
}

impl Axis {
    pub fn preferences(&self) -> TimelineView {
        TimelineView {
            width_ms: self.width,
            span_ms: self.span_width,
            compress_idle: self.compress_idle,
            ..TimelineView::default()
        }
    }

    pub fn restore(view: TimelineView) -> Self {
        // The largest span a window can request is u32::MAX minutes. Keep corrupt values out of time arithmetic.
        let maximum = i64::from(u32::MAX) * MINUTE;
        let valid_width =
            (view.width_ms == 0 && view.span_ms == 0) || (MIN_WINDOW as i64..=maximum).contains(&view.width_ms);
        if !valid_width || !(0..=maximum).contains(&view.span_ms) || view.span_ms % MINUTE != 0 {
            return Self::restore(TimelineView::default());
        }
        Self { width: view.width_ms, span_width: view.span_ms, compress_idle: view.compress_idle, ..Self::default() }
    }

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
        self.anchor = None;
        self.grab = None;
    }

    pub fn drag(&mut self, start: Option<f64>, offset: f64) {
        if let Some(at) = start {
            self.grab = self.shown.as_ref().filter(|_| (0.0..=1.0).contains(&at)).map(|shown| Grab {
                time: shown.time(at),
                at,
                from_live: self.anchor.is_none(),
            });
        }
        let Some(grab) = &self.grab else { return };
        if offset.is_finite() {
            // A clock tick during the drag must not move the user's return point.
            self.anchor = (!(grab.from_live && offset <= 0.0)).then_some((grab.time, grab.at + offset));
        }
    }

    pub fn pan(&mut self, forward: bool) {
        self.grab = None;
        if let Some(shown) = &self.shown
            && if forward { shown.live_edge.is_none() } else { shown.origin > 0.0 }
        {
            self.anchor = Some((shown.time(if forward { 1.0 } else { 0.0 }), 0.5));
        }
    }

    pub fn focus(&mut self, at: f64) {
        self.grab = None;
        if let Some(shown) = &self.shown
            && (0.0..=1.0).contains(&at)
            && shown.width > MIN_WINDOW
        {
            self.anchor = Some((shown.time(at), 0.5));
            self.width = (shown.width / 4.0).round().max(MIN_WINDOW) as i64;
        }
    }

    pub fn wheel(&mut self, at: f64, inward: bool) {
        if (0.0..=1.0).contains(&at) {
            self.zoom(if self.anchor.is_none() { 1.0 } else { at }, inward);
        }
    }

    pub fn zoom(&mut self, at: f64, inward: bool) {
        self.grab = None;
        let Some(shown) = &self.shown else { return };
        if !(0.0..=1.0).contains(&at) {
            return;
        }
        // Several wheel steps can arrive before the next view is drawn.
        let old = if self.width == 0 { shown.scale.fit } else { (self.width as f64).min(shown.limit) };
        let width = if inward && old > MIN_WINDOW {
            (old / 2.0).round().max(MIN_WINDOW)
        } else if !inward && old < shown.limit {
            (old * 2.0).min(shown.limit)
        } else {
            return;
        };
        // The fitted length can be fractional, but a zoom step rounds to milliseconds.
        if !inward && shown.limit - width < 1.0 && shown.limit == shown.scale.fit {
            self.span(0);
            return;
        }
        if self.anchor.is_some() || at != 1.0 {
            self.anchor = Some((shown.time(at), at));
        }
        self.width = width as i64;
    }

    pub(crate) fn visible(&self) -> Option<(i64, i64)> {
        let window = self.shown.as_ref()?;
        let end = if window.live_edge.is_some() { i64::MAX } else { window.time(1.0) };
        Some((window.time(0.0), end))
    }

    pub(super) fn layout(&mut self, runs: impl Iterator<Item = (i64, i64)>, now: i64) -> (&Window, Schedule) {
        let scale = Scale::new(runs, now, self.compress_idle, self.width, self.pixels);
        let limit = if scale.has_idle { scale.fit } else { scale.fit.max(self.span_width as f64) };
        let width = if self.width == 0 || scale.has_idle && self.width as f64 >= scale.fit {
            scale.fit
        } else {
            self.width as f64
        };
        let latest = scale.project(now) - width;
        // Summing the same bands in a different order can leave a fraction of a pixel.
        let latest = if width == scale.fit { latest.min(0.0) } else { latest };
        let earliest = latest.min(0.0);
        let desired = self.anchor.map_or(latest, |(time, at)| scale.project(time) - at * width);
        // The last pixel may span several rounded timestamps, especially inside a compressed gap.
        let show_now = latest - desired <= width / self.pixels || earliest == latest;
        let origin = if show_now {
            self.anchor = None;
            latest
        } else {
            desired.max(earliest)
        };
        let live_edge = show_now.then_some(now);
        let window = self.shown.insert(Window { scale, origin, width, limit, live_edge });
        let precise = width < MINUTE as f64;
        let gaps = window.gaps();
        let (start, end) = (window.time(0.0), window.time(1.0));
        let schedule = Schedule {
            now: 1.0,
            show_now,
            live: show_now,
            compress_idle: self.compress_idle,
            clock: format!("Now {}", &stamp(now, precise)[11..]),
            earlier: origin > earliest,
            later: origin < latest,
            zoom_at: if show_now { 1.0 } else { 0.5 },
            can_zoom_in: width > MIN_WINDOW,
            can_zoom_out: width < limit,
            range: range(start, end, precise),
            short_range: format!("{} – {}", tick(start, MINUTE), tick(end, MINUTE)),
            marks: window.marks(self.pixels, &gaps, show_now),
            gaps,
            ..Schedule::default()
        };
        (window, schedule)
    }
}

impl Window {
    pub(super) fn time(&self, at: f64) -> i64 {
        if at == 1.0
            && let Some(now) = self.live_edge
        {
            return now;
        }
        self.scale.restore(self.origin + self.width * at)
    }

    pub(super) fn at(&self, time: i64) -> f64 {
        if self.live_edge == Some(time) {
            return 1.0;
        }
        (self.scale.project(time) - self.origin) / self.width
    }

    pub(super) fn clip(&self, start: i64, end: i64) -> Option<(f64, f64)> {
        let left = self.at(start);
        if start == end {
            return (0.0..=1.0).contains(&left).then_some((left, 0.0));
        }
        let left = left.max(0.0);
        let right = self.at(end).min(1.0);
        (right > left).then_some((left, right - left))
    }

    fn gaps(&self) -> Vec<Gap> {
        self.scale
            .gaps
            .iter()
            .filter_map(|gap| {
                let (left, width) = self.clip(gap.start, gap.end)?;
                let length = gap.end - gap.start;
                let duration = timeline::duration(length);
                let when = range(gap.start, gap.end, length < MINUTE);
                Some(Gap {
                    left,
                    width,
                    label: format!("// {}", duration.trim_end_matches(" 0 s")),
                    about: format!("All computers idle for {duration} · {when}"),
                })
            })
            .collect()
    }

    fn marks(&self, pixels: f64, gaps: &[Gap], show_now: bool) -> Vec<Mark> {
        let count = ((pixels / 100.0) as i64).clamp(2, 200);
        let target = self.width as i64 / count;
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
        let from = self.time(0.0);
        let until = self.time(1.0);
        let midnight = milliseconds_at_midnight(from);
        let next_tick = |start: i64| start + (midnight - start).rem_euclid(every);
        let mut time = next_tick(from);
        let mut marks = Vec::new();
        let inset = if every < 1000 { 45.0 } else { 30.0 };
        let show_end = !show_now && pixels >= 160.0;
        let reserved = if show_end { 160.0 } else { 70.0 };
        while time < until {
            // Jump straight across idle intervals even at millisecond zoom.
            let index = self.scale.gaps.partition_point(|gap| gap.end <= time);
            if let Some(gap) = self.scale.gaps.get(index)
                && gap.start <= time
            {
                time = next_tick(gap.end);
                continue;
            }
            let at = self.at(time);
            let next = gaps.partition_point(|gap| (at - gap.left - gap.width) * pixels >= inset);
            let room = at * pixels >= inset
                && (1.0 - at) * pixels >= inset + reserved
                && gaps.get(next).is_none_or(|gap| (gap.left - at) * pixels >= inset);
            if room {
                marks.push(Mark { at, text: tick(time, every), gone: true });
            }
            time += every;
        }
        if show_end {
            // The window offsets this label to leave the actual clock at Now.
            marks.push(Mark { at: 1.0, text: stamp(until, self.width < MINUTE as f64)[11..].into(), gone: false });
        }
        marks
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
