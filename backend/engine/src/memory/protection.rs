//! Decisions only. The engine owns the processes and records the evidence.

use comsolq_shared::settings::Thresholds;
use std::collections::VecDeque;

/// Allow a single retry after a late allocation failure.
pub fn after_out_of_memory(booked: u32, retried: bool) -> Option<u32> {
    (!retried).then(|| booked.saturating_add(booked.div_ceil(2)))
}

pub use comsolq_shared::settings::Pressure;

pub fn pressure(free_gb: f64, total_gb: f64) -> Pressure {
    Thresholds::default().pressure(total_gb - free_gb, total_gb)
}

/// Start sampling after the mesh is known. Read the request one second after a large jump.
#[derive(Default)]
pub struct RequestWatch {
    samples: VecDeque<(f64, f64)>,
    read_at: Option<f64>,
    highest: f64,
}

impl RequestWatch {
    pub fn sample(&mut self, now: f64, reserved_gb: f64, used_gb: f64) -> Option<f64> {
        while self.samples.front().is_some_and(|(time, _)| now - time > 1.) {
            self.samples.pop_front();
        }
        if self.read_at.is_none()
            && self.samples.iter().any(|(_, old)| {
                let jump = reserved_gb - old;
                jump >= 3. && jump > used_gb
            })
        {
            self.read_at = Some(now + 1.);
        }
        self.samples.push_back((now, reserved_gb));
        if self.read_at.is_some_and(|at| now >= at) {
            self.read_at = None;
            if reserved_gb > self.highest {
                self.highest = reserved_gb;
                return Some(reserved_gb);
            }
        }
        None
    }
}
