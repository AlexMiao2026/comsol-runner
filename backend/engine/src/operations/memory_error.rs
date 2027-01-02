//! Keep the evidence and the limit at the time of failure. Both can change before a later wait.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) enum MemoryError {
    TooLarge { earlier: bool, request_mb: Option<u64>, observed_mb: u64, limit_gb: u32 },
    Refused { cap_mb: u32 },
    Allocation { peak_mb: u32, cap_mb: Option<u32> },
}

fn gb(mb: u64) -> String {
    if mb.is_multiple_of(1024) { format!("{} GB", mb / 1024) } else { format!("{:.3} GB", mb as f64 / 1024.) }
}

impl MemoryError {
    pub(crate) fn allocation(peak_mb: u32, cap_mb: Option<u32>) -> String {
        let mut text = format!("Python could not allocate memory. Windows Commit peaked at {peak_mb} MiB.");
        if let Some(cap) = cap_mb {
            text.push_str(&format!(" The last job limit was {cap} MiB."));
        }
        text
    }

    pub(crate) fn message_for(&self, python: bool) -> String {
        match *self {
            Self::Allocation { peak_mb, cap_mb } => format!(
                "{} Reduce concurrent work or the problem size. See script.log.",
                Self::allocation(peak_mb, cap_mb)
            ),
            Self::TooLarge { earlier, request_mb, observed_mb, limit_gb } => {
                let mut text = String::from("Too large for every computer.");
                let subject = match (python, earlier) {
                    (true, true) => "An earlier Python run",
                    (true, false) => "The Python script",
                    (false, true) => "An earlier solve",
                    (false, false) => "The solver",
                };
                if let Some(request) = request_mb {
                    text.push_str(&format!(" {subject} requested {} of RAM.", gb(request)));
                }
                if observed_mb > request_mb.unwrap_or_default() {
                    let subject = if request_mb.is_some() { "It" } else { subject };
                    text.push_str(&format!(" {subject} needed at least {} of RAM.", gb(observed_mb)));
                }
                let program = if python { "Python" } else { "COMSOL" };
                format!("{text} {program} could use at most {limit_gb} GB.")
            }
            Self::Refused { cap_mb } if python => format!(
                "Python ran out of memory. Windows Commit reached the {} limit. Check system Commit headroom.",
                gb(u64::from(cap_mb))
            ),
            Self::Refused { cap_mb } => format!(
                "Out of memory. Windows Commit reached the {} limit. The run needed more. Try a coarser mesh, symmetry or an iterative solver.",
                gb(u64::from(cap_mb))
            ),
        }
    }

    pub(crate) fn detail(self, stage: Option<String>) -> serde_json::Result<String> {
        serde_json::to_string(&Detail { memory: self, stage })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Detail {
    pub memory: MemoryError,
    pub stage: Option<String>,
}

pub(super) fn evidence(detail: &str) -> Option<Detail> {
    detail.starts_with('{').then(|| serde_json::from_str(detail).ok()).flatten()
}

pub(crate) fn stage(detail: String) -> Option<String> {
    match evidence(&detail) {
        Some(saved) => saved.stage,
        None => Some(detail),
    }
}
