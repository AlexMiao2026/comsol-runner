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
    /// A solver's request has to fit even if an agent fixed a smaller booking.
    pub needed_gb: u32,
    /// Extra space in the Windows commit limit, beyond RAM.
    pub extra_reserved_gb: f64,
    pub gpu_gb: f64,
    pub seconds: Option<f64>,
}

impl Default for Estimate {
    fn default() -> Self {
        Self {
            gb: 16,
            source: "until the solver says what it needs".into(),
            needed_gb: 0,
            extra_reserved_gb: 0.,
            gpu_gb: 0.,
            seconds: None,
        }
    }
}

impl Estimate {
    pub fn solver(&mut self, ram_gb: f64) {
        if ram_gb <= 0. || !ram_gb.is_finite() || (self.needed_gb > 0 && booking(ram_gb) < self.gb) {
            return;
        }
        self.needed_gb = self.needed_gb.max(ram_gb.ceil() as u32);
        self.gb = booking(ram_gb);
        self.source = format!("from the solver's request of {ram_gb:.1} GB plus 30%");
    }
}

pub fn booking(gb: f64) -> u32 {
    (gb * 1.3).ceil().max(3.) as u32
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
    for relation in [Match::Setup, Match::Batch] {
        let matches: Vec<_> = runs.iter().copied().filter(|r| r.related == relation).collect();
        if !matches.is_empty() {
            let count = matches.len();
            let what = if relation == Match::Setup { "of this setup" } else { "in this batch" };
            let source = format!("from {count} earlier {} {what} plus 30%", if count == 1 { "run" } else { "runs" });
            let mut result = from_peaks(&matches, None, source);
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
        result.extra_reserved_gb = result.extra_reserved_gb.max((run.reserved_gb - run.gb) * factor * 1.3);
        result.gpu_gb = result.gpu_gb.max(run.gpu_gb * factor * 1.3);
    }
    result.gb = booking(gb);
    result
}

#[cfg(test)]
mod tests;
