//! The worker sends only significant changes and a two-second heartbeat to the database thread.
use super::{Event, Requests, Run, Sample, Spec, check_folder, detached, logs::Progress, paths};
use crate::memory::RequestWatch;
use crate::runs::Counters;
use std::fs::File;
use std::io::{self, Write};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MB: u64 = 1024 * 1024;
const QUARTER: Duration = Duration::from_millis(250);
const PYTHON_TOTALS: &str = ",cpu_seconds,peak_memory_mb,peak_reserved_mb";

#[derive(Default)]
pub(super) struct Monitor {
    cpu: Option<(Instant, f64)>,
    last_read: Option<Instant>,
    sent: Option<(Instant, Sample)>,
    csv_cpu: Option<(Instant, f64)>,
    watch: RequestWatch,
    unknowns: Option<u64>,
    sample: Sample,
    python: bool,
    file: Option<File>,
    paused_at: Option<Instant>,
    paused: Duration,
}

impl Monitor {
    pub fn open(spec: &Spec) -> io::Result<Self> {
        check_folder(&spec.work)?;
        let path = spec.work.join(paths::USAGE);
        let mut file = if spec.resume.is_some() && paths::exists(&path)? {
            paths::open_checked(&path, true)?
        } else {
            File::create_new(path)?
        };
        let python = spec.python.is_some();
        if file.metadata()?.len() == 0 {
            let totals = if python { PYTHON_TOTALS } else { "" };
            writeln!(file, "unix_ms,cores,memory_mb,reserved_mb,gpu_mb,request_mb,cap_mb,frozen{totals}")?;
        }
        Ok(Self { file: Some(file), python, ..Default::default() })
    }

    pub fn warning(&mut self, text: String) {
        self.sample.warning = Some(text);
    }

    pub fn active(&self, start: Instant) -> Duration {
        self.paused_at.unwrap_or_else(Instant::now).saturating_duration_since(start).saturating_sub(self.paused)
    }

    fn pause(&mut self, now: Instant, frozen: bool) {
        if frozen {
            self.paused_at.get_or_insert(now);
        } else if let Some(at) = self.paused_at.take() {
            self.paused += now - at;
        }
        self.sample.frozen = frozen;
    }

    fn apply(&mut self, child: &Run, requests: &mut Requests, now: Instant) -> bool {
        let cap = requests.cap.take();
        let mut freeze = requests.freeze.take();
        if self.last_read.is_none() {
            match child.frozen() {
                Ok(value) => self.pause(now, value),
                Err(e) => self.warning(format!("Cannot check whether the run is frozen. {e}")),
            }
        }
        if requests.stop {
            freeze = self.sample.frozen.then_some(false);
        }
        if let Some(mb) = cap
            && let Err(e) = child.cap(mb)
        {
            self.warning(format!("Cannot set the Commit cap to {mb} MB. {e}"));
        }
        if let Some(value) = freeze {
            match child.freeze(value) {
                Ok(()) => self.pause(now, value),
                Err(e) => self.warning(format!("Cannot {} the run. {e}", if value { "freeze" } else { "resume" })),
            }
        }
        cap.is_some() || freeze.is_some()
    }

    fn observe(&mut self, now: Instant, start: Instant, counters: Counters, progress: &mut Progress) {
        let sample = &mut self.sample;
        match self.cpu {
            Some((at, before)) if now - at >= Duration::from_millis(200) => {
                sample.cores = (counters.cpu - before).max(0.) / (now - at).as_secs_f64();
                self.cpu = Some((now, counters.cpu));
            }
            None => self.cpu = Some((now, counters.cpu)),
            _ => {}
        }
        sample.unavailable = false;
        sample.memory_mb = counters.memory.div_ceil(MB);
        sample.reserved_mb = counters.committed.map(|n| n.div_ceil(MB));
        sample.cap_mb = counters.cap_mb;
        progress.peak_memory_mb = progress.peak_memory_mb.max(sample.memory_mb);
        progress.peak_reserved_mb = progress
            .peak_reserved_mb
            .max(counters.peak_commit.unwrap_or(0).div_ceil(MB))
            .max(sample.reserved_mb.unwrap_or(0));
        if self.unknowns != progress.unknowns {
            self.unknowns = progress.unknowns;
            self.watch = RequestWatch::default();
        }
        if let Some(committed) = counters.committed
            && self.unknowns.is_some()
            && !progress.first_solve_over
            && !sample.frozen
            && let Some(request) = self.watch.sample(
                (now - start).as_secs_f64(),
                committed as f64 / (1024 * MB) as f64,
                counters.memory as f64 / (1024 * MB) as f64,
            )
        {
            sample.request_mb = Some((request * 1024.).ceil() as u64);
        }
    }

    /// A Python script can start and exit between two ordinary samples.
    pub fn final_sample(&mut self, child: &Run, progress: &mut Progress) {
        match child.final_counters() {
            Ok(Some(totals)) => self.record_totals(Instant::now(), totals, progress),
            Ok(None) => {}
            Err(e) => self.warning(format!("Cannot read the final resource counters. {e}")),
        }
    }

    fn record_totals(&mut self, at: Instant, totals: Counters, progress: &mut Progress) {
        progress.cpu_seconds = Some(totals.cpu);
        progress.peak_memory_mb = progress.peak_memory_mb.max(totals.memory.div_ceil(MB));
        progress.peak_reserved_mb = progress.peak_reserved_mb.max(totals.peak_commit.unwrap_or_default().div_ceil(MB));
        self.record(at, totals.cpu, Some(progress));
    }

    fn record(&mut self, now: Instant, cpu: f64, totals: Option<&Progress>) {
        let Some(file) = self.file.as_mut() else { return };
        // Report CPU averaged across the CSV interval. The first row has no baseline.
        let cores = self
            .csv_cpu
            .replace((now, cpu))
            .and_then(|(at, before)| (now > at && cpu >= before).then(|| (cpu - before) / (now - at).as_secs_f64()));
        let extra = match totals {
            Some(p) => format!(
                ",{cpu:.7},{},{}",
                p.peak_memory_mb,
                if p.peak_reserved_mb > 0 { p.peak_reserved_mb.to_string() } else { String::new() }
            ),
            None if self.python => ",,,".into(),
            None => String::new(),
        };
        // A completed process has no live allocation. Its peaks have separate columns.
        let ended = Sample::default();
        let sample = if totals.is_some() { &ended } else { &self.sample };
        if let Err(e) = write_sample(file, sample, now, cores, &extra) {
            self.file = None;
            self.warning(format!("Cannot write usage.csv. {e}"));
        }
    }

    pub fn finish(&mut self, send: &mut impl FnMut(Event) -> bool) -> io::Result<()> {
        if let Some((at, cpu)) = self.cpu
            && self.csv_cpu.is_none_or(|(written, _)| at > written)
        {
            self.record(at, cpu, None);
        }
        let pending_cap = self.sent.as_ref().is_some_and(|(_, last)| last.cap_mb != self.sample.cap_mb);
        if (pending_cap || self.sample.warning.is_some()) && !send(Event::Usage(self.sample.clone())) {
            return Err(detached());
        }
        Ok(())
    }

    pub fn tick(
        &mut self,
        child: &Run,
        requests: &mut Requests,
        progress: &mut Progress,
        start: Instant,
        send: &mut impl FnMut(Event) -> bool,
    ) -> io::Result<()> {
        let now = Instant::now();
        let interval = if progress.first_solve_over { Duration::from_secs(1) } else { QUARTER };
        if !self.apply(child, requests, now)
            && self.last_read.is_some_and(|at| now - at < interval)
            && self.unknowns == progress.unknowns
        {
            return Ok(());
        }
        self.last_read = Some(now);
        match child.counters() {
            Ok(counters) => {
                let cpu = counters.cpu;
                self.observe(now, start, counters, progress);
                #[cfg(feature = "test-lab")]
                if crate::lab::synthetic() {
                    crate::lab::reading(child.identity().pid, &mut self.sample)?;
                }
                if self.csv_cpu.is_none_or(|(at, _)| now - at >= Duration::from_secs(5)) {
                    self.record(now, cpu, None);
                }
            }
            Err(e) => {
                self.sample.unavailable = true;
                self.warning(format!("Cannot read the run's memory and processor use. {e}"));
            }
        }
        if self
            .sent
            .as_ref()
            .is_none_or(|(at, previous)| now - *at >= Duration::from_secs(2) || changed(previous, &self.sample))
        {
            self.sent = Some((now, self.sample.clone()));
            if !send(Event::Usage(self.sample.clone())) {
                return Err(detached());
            }
        }
        self.sample.warning = None;
        Ok(())
    }
}

fn changed(a: &Sample, b: &Sample) -> bool {
    let near_limit = Sample::near_commit_cap;
    // Echoing every small cap adjustment makes one reading trigger another round of
    // adjustments on all workers. Away from pressure the heartbeat reports the new cap.
    let urgent_cap = b.frozen || near_limit(a) || near_limit(b) || a.cap_mb.is_none() || b.cap_mb.is_none();
    a.unavailable != b.unavailable
        || a.frozen != b.frozen
        || (a.cap_mb != b.cap_mb && urgent_cap)
        || a.warning != b.warning
        || a.request_mb != b.request_mb
        || near_limit(a) != near_limit(b)
        || a.memory_mb.abs_diff(b.memory_mb) >= 64
        || a.reserved_mb.unwrap_or(0).abs_diff(b.reserved_mb.unwrap_or(0)) >= 64
}

fn write_sample(file: &mut File, s: &Sample, at: Instant, cores: Option<f64>, extra: &str) -> io::Result<()> {
    let time = (SystemTime::now() - at.elapsed()).duration_since(UNIX_EPOCH).map_err(io::Error::other)?;
    let field = |mb: Option<u64>| mb.map(|n| n.to_string()).unwrap_or_default();
    writeln!(
        file,
        "{},{},{},{},{},{},{},{}{extra}",
        time.as_millis(),
        cores.map(|value| format!("{value:.3}")).unwrap_or_default(),
        s.memory_mb,
        field(s.reserved_mb),
        field(s.gpu_mb),
        field(s.request_mb),
        field(s.cap_mb),
        s.frozen
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_echoes_wait_for_the_heartbeat_only_away_from_pressure() {
        let mut a = Sample { memory_mb: 1024, reserved_mb: Some(2048), cap_mb: Some(6000), ..Default::default() };
        let mut b = Sample { cap_mb: Some(5000), ..a.clone() };
        assert!(!changed(&a, &b));
        let mut m = Monitor { sent: Some((Instant::now(), a.clone())), sample: b.clone(), ..Default::default() };
        let mut last = None;
        m.finish(&mut |event| {
            last = Some(event);
            true
        })
        .unwrap();
        assert!(matches!(last, Some(Event::Usage(Sample { cap_mb: Some(5000), .. }))));
        b.cap_mb = Some(2200);
        assert!(changed(&a, &b));
        assert!(changed(&b, &a));
        b.cap_mb = Some(5000);
        a.frozen = true;
        b.frozen = true;
        assert!(changed(&a, &b));
    }

    #[test]
    fn short_run_writes_the_last_interval_and_leaves_unknown_fields_empty() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(paths::USAGE);
        let mut monitor = Monitor { file: Some(File::create_new(&path)?), ..Default::default() };
        let end = Instant::now();
        monitor.record(end - Duration::from_secs(2), 1., None);
        monitor.cpu = Some((end, 4.));
        monitor.sample.memory_mb = 123;
        monitor.finish(&mut |_| false)?;
        let csv = std::fs::read_to_string(path)?;
        let fields: Vec<_> = csv.lines().map(|s| s.split_once(',').unwrap().1).collect();
        assert_eq!(fields, [",0,,,,,false", "1.500,123,,,,,false"]);
        Ok(())
    }

    #[test]
    fn exit_counters_cover_a_script_shorter_than_one_sample() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(paths::USAGE);
        let mut monitor = Monitor { python: true, file: Some(File::create_new(&path)?), ..Default::default() };
        let mut p = Progress::default();
        p.peak_reserved_mb = 64;
        let totals = Counters { cpu: 0.0625, memory: 16 * MB + 1, peak_commit: Some(30 * MB), ..Default::default() };
        let end = Instant::now();
        monitor.record(end - Duration::from_millis(100), 0., None);
        monitor.record_totals(end, totals, &mut p);
        monitor.finish(&mut |_| false)?;
        assert_eq!(p.cpu_seconds, Some(0.0625));
        assert_eq!((p.peak_memory_mb, p.peak_reserved_mb), (17, 64));
        let csv = std::fs::read_to_string(path)?;
        let fields: Vec<_> = csv.lines().map(|s| s.split_once(',').unwrap().1).collect();
        assert_eq!(fields, [",0,,,,,false,,,", "0.625,0,,,,,false,0.0625000,17,64"]);
        Ok(())
    }

    #[test]
    fn request_needs_a_mesh_and_a_jump_in_the_first_solve() {
        let start = Instant::now();
        let mut m = Monitor::default();
        let mut p = Progress::default();
        let read = |m: &mut Monitor, p: &mut Progress, quarter, gb| {
            let at = start + QUARTER * quarter;
            let counters = Counters {
                cpu: quarter as f64 * 0.5,
                memory: MB * 1024,
                committed: Some(MB * 1024 * gb),
                ..Default::default()
            };
            m.observe(at, start, counters, p);
        };
        read(&mut m, &mut p, 0, 1);
        read(&mut m, &mut p, 1, 6);
        read(&mut m, &mut p, 5, 6);
        assert_eq!(m.sample.request_mb, None);
        p.unknowns = Some(123);
        read(&mut m, &mut p, 6, 2);
        read(&mut m, &mut p, 7, 6);
        read(&mut m, &mut p, 10, 7);
        assert_eq!(m.sample.request_mb, None);
        read(&mut m, &mut p, 11, 8);
        assert_eq!(m.sample.request_mb, Some(8192));
        assert_eq!(m.sample.cores, 2.);
        p.first_solve_over = true;
        read(&mut m, &mut p, 12, 15);
        read(&mut m, &mut p, 16, 15);
        assert_eq!(m.sample.request_mb, Some(8192));
        assert_eq!(p.peak_reserved_mb, 15 * 1024);
        let mut sample = m.sample.clone();
        sample.memory_mb += 1;
        assert!(!changed(&sample, &m.sample));
        sample.frozen = true;
        assert!(changed(&sample, &m.sample));
    }
}
