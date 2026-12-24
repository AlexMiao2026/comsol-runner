//! Decisions only. The engine owns the processes and records the evidence.

use super::booking;
use comsolq_shared::queue::Job;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Book(u32),
    Freeze(u32),
    Retry { gb: u32, alone: bool },
    TooLarge,
}

/// All room figures include this run's share. Only observed need can rule out a computer.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub here: u32,
    pub largest: u32,
    pub starts_here: u32,
    pub floor: u32,
}

impl Room {
    /// Use the solver request, or the peak when the first solve ends. On a Mac only RAM is visible.
    pub fn measured(self, gb: f64, ram_only: bool) -> Decision {
        let target = if ram_only { (gb * 1.7).ceil().max(3.) as u32 } else { booking(gb) };
        if gb > f64::from(self.largest) {
            Decision::TooLarge
        } else if gb > f64::from(self.here) || self.floor > self.here {
            Decision::Retry { gb: target.max(self.floor), alone: self.starts_here >= 2 }
        } else {
            Decision::Book(target.max(self.floor).min(self.here))
        }
    }

    /// After the first solve keep up with actual use, even if no request was seen.
    pub fn watching(self, booked: u32, used: f64, cap: f64, others_running: bool) -> Decision {
        if used > f64::from(self.largest) {
            Decision::TooLarge
        } else if others_running && used >= cap * 0.9 {
            Decision::Freeze(booking(used).max(booked))
        } else if used > f64::from(self.here) {
            Decision::Retry { gb: booking(used), alone: self.starts_here >= 2 }
        } else {
            Decision::Book(booked.max(used.ceil() as u32))
        }
    }
}

/// Allow a single retry after a late allocation failure.
pub fn after_out_of_memory(booked: u32, retried: bool) -> Option<u32> {
    (!retried).then(|| booked.saturating_add(booked.div_ceil(2)))
}

/// Caps in MB. If even the bookings no longer fit, first freeze or stop a run.
pub fn caps(available_mb: u64, booked_mb: &[u64]) -> Option<Vec<u64>> {
    if booked_mb.is_empty() {
        return Some(vec![]);
    }
    let free = booked_mb.iter().try_fold(available_mb, |left, &mb| left.checked_sub(mb))?;
    let share = free / booked_mb.len() as u64;
    Some(booked_mb.iter().map(|mb| mb + share).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Hold,
    Freeze,
    Stop,
}

pub fn pressure(free_gb: f64, total_gb: f64) -> Pressure {
    if free_gb < total_gb * 0.03 {
        Pressure::Stop
    } else if free_gb < total_gb * 0.05 {
        Pressure::Freeze
    } else if free_gb < total_gb * 0.10 {
        Pressure::Hold
    } else {
        Pressure::Normal
    }
}

pub fn newest_low_priority<'a>(jobs: &'a [Job], machine: &str) -> Option<&'a Job> {
    jobs.iter().filter(|j| j.is_active() && j.machine.as_deref() == Some(machine)).max_by(|a, b| {
        a.priority.cmp(&b.priority).then_with(|| a.start.unwrap_or_default().total_cmp(&b.start.unwrap_or_default()))
    })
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
