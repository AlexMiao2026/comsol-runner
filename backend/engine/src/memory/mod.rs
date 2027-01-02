//! Bookings use whole GB. Observations keep fractions until the last step.

mod protection;
mod standard;

pub use protection::*;
pub use standard::{Standard, standard};

/// Compare only completed runs of the same study kind. Keep CPU and GPU runs apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Setup,
    Batch,
    PythonTrial,
    Script,
    Study,
}

#[derive(Clone, Debug)]
pub struct Peak {
    pub related: Match,
    pub unknowns: Option<u64>,
    pub gpu: bool,
    pub gb: f64,
    pub reserved_gb: f64,
    pub gpu_gb: f64,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub gb: u32,
    pub source: String,
    /// A measured RAM requirement must fit even for a fixed booking.
    pub needed_gb: u32,
    /// Absolute Windows Commit estimate. Zero means no observation.
    pub commit_gb: f64,
    /// Host-specific minimum after an actual allocation failure. Zero for ordinary submissions.
    pub retry_commit_gb: f64,
    pub gpu_gb: f64,
    pub seconds: Option<f64>,
}

impl Default for Estimate {
    fn default() -> Self {
        Self {
            gb: 16,
            source: "until the first RAM peak".into(),
            needed_gb: 0,
            commit_gb: 0.,
            retry_commit_gb: 0.,
            gpu_gb: 0.,
            seconds: None,
        }
    }
}

impl Estimate {
    pub fn commit_mb(&self, booked: u32, live: Option<u64>) -> u64 {
        let estimate =
            if self.commit_gb > 0. { (self.commit_gb * 1024.).ceil() as u64 } else { u64::from(booked) * 1024 };
        estimate.max(live.unwrap_or(0))
    }

    pub fn observed_ram(&mut self, ram_gb: f64) {
        if ram_gb <= 0. || !ram_gb.is_finite() || (self.needed_gb > 0 && booking(ram_gb) < self.gb) {
            return;
        }
        self.needed_gb = self.needed_gb.max(ram_gb.ceil() as u32);
        self.gb = booking(ram_gb);
        self.source = format!("from observed RAM of {ram_gb:.1} GB plus 30%");
    }
}

pub fn booking(gb: f64) -> u32 {
    (gb * 1.3).ceil().max(1.) as u32
}

/// Keep headroom for the next allocation even after a solver releases its buffers.
pub fn commit_with_margin(mb: u64) -> u64 {
    mb.saturating_add(mb.saturating_mul(3).div_ceil(10))
}

fn median(runs: &[&Peak]) -> Option<f64> {
    let mut times: Vec<_> = runs.iter().map(|r| r.seconds).filter(|s| *s > 0. && s.is_finite()).collect();
    times.sort_unstable_by(f64::total_cmp);
    let high = *times.get(times.len() / 2)?;
    Some((times[(times.len() - 1) / 2] + high) / 2.)
}

/// COMSOL itself takes about 0.7 GB. Only the rest grows with the mesh.
const EMPTY: f64 = 0.7;

pub fn estimate(kind: &str, unknowns: Option<u64>, gpu: bool, history: &[Peak]) -> Estimate {
    let runs: Vec<_> = history.iter().filter(|p| p.gpu == gpu && p.gb > 0. && p.gb.is_finite()).collect();
    for relation in [Match::Setup, Match::Batch, Match::PythonTrial] {
        let matches: Vec<_> = runs.iter().copied().filter(|r| r.related == relation).collect();
        if !matches.is_empty() {
            let count = matches.len();
            let what = match relation {
                Match::Setup => "of this setup",
                Match::PythonTrial => "with matching inputs",
                _ => "in this batch",
            };
            let source = format!("from {count} earlier {} {what} plus 30%", if count == 1 { "run" } else { "runs" });
            let mut result = from_peaks(&matches, None, source);
            // A single parameter trial gives no measure of the spread. Keep more room until the second.
            if relation == Match::PythonTrial && count == 1 {
                result.gb = (matches[0].gb * 2.).ceil().max(1.) as u32;
                result.source = "twice the RAM peak of one earlier parameter trial".into();
            }
            result.seconds = median(&matches);
            return result;
        }
    }

    let Some(wanted) = unknowns.filter(|n| *n > 0) else { return Estimate::default() };
    let sized: Vec<_> = runs.into_iter().filter(|p| p.unknowns.is_some_and(|n| n > 0)).collect();
    let distance = |p: &Peak| (p.unknowns.unwrap() as f64 / wanted as f64).ln().abs();
    if let Some(nearest) =
        sized.iter().filter(|p| p.related == Match::Script).min_by(|a, b| distance(a).total_cmp(&distance(b)))
    {
        let matches: Vec<_> =
            sized.iter().copied().filter(|p| p.related == Match::Script && p.unknowns == nearest.unknowns).collect();
        return from_peaks(&matches, Some(wanted), "from the same script at another size plus 30%".into());
    }
    let similar: Vec<_> = sized.into_iter().filter(|p| distance(p) <= 1.5_f64.ln() + f64::EPSILON).collect();
    if !similar.is_empty() {
        return from_peaks(&similar, Some(wanted), "from the same kind of study at a similar size plus 30%".into());
    }
    match standard(kind, wanted) {
        Some(cases) => Estimate {
            gb: booking(cases.compact.max(cases.thin).max(cases.section)),
            source: "from standard cases plus 30%".into(),
            ..Estimate::default()
        },
        None => Estimate::default(),
    }
}

fn from_peaks(runs: &[&Peak], wanted: Option<u64>, source: String) -> Estimate {
    let mut gb = 0_f64;
    let mut result = Estimate { source, ..Estimate::default() };
    for run in runs {
        let ratio = wanted.map_or(1., |n| n as f64 / run.unknowns.unwrap() as f64);
        let factor = if ratio > 1. { ratio.powf(1.2) } else { ratio };
        gb = gb.max(EMPTY + (run.gb - EMPTY).max(0.) * factor);
        result.commit_gb = result.commit_gb.max(run.reserved_gb * factor * 1.3);
        result.gpu_gb = result.gpu_gb.max(run.gpu_gb * factor * 1.3);
    }
    result.gb = booking(gb);
    result
}

#[cfg(test)]
mod tests;
