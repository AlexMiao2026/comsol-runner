//! One decision for the queue, previews and dispatch. Only the actor can apply it.
//!
//! ```text
//! running jobs + measurements -> current capacity per computer
//! waiting jobs in queue order  -> immediate starts or selective Cutoff stops
//! ```

mod machine;
mod resources;

use crate::memory::Estimate;
use comsolq_shared::State;
use comsolq_shared::queue::{Job, Priority};
use machine::Computer;
use resources::Resources;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Inputs {
    pub jobs: HashMap<String, Demand>,
    pub machines: HashMap<String, Limits>,
    /// Only for a checked replay executable and a separate test home.
    pub replay: bool,
    /// Interrupted or stopping jobs, keyed by victim and held until the named Cutoff finishes.
    pub cutoff_holds: HashMap<String, String>,
    /// Online helpers whose registered link negotiated the same replay mode.
    pub replay_helpers: HashSet<String>,
    /// Local mesh workers, including ones with no submission yet.
    pub probes: u32,
    pub mesh_usage: crate::runs::worker::Sample,
}

#[derive(Default)]
pub struct Demand {
    /// Submission time, submission number and batch member, independent of queue edits and retries.
    pub submitted: (i64, i64, i64),
    pub collecting: bool,
    pub cpu: Estimate,
    pub gpu: Estimate,
    /// A script's minimum in GB.
    pub minimum: u32,
    pub alone: bool,
    pub gpu_failed: bool,
    pub replacing_active: bool,
    pub measuring: bool,
}

impl Demand {
    fn estimate(&self, gpu: bool) -> &Estimate {
        if gpu { &self.gpu } else { &self.cpu }
    }
}

#[derive(Clone, Default)]
pub struct Limits {
    /// Available to all managed runs together, excluding other programs.
    pub gpu_gb: Option<f64>,
    /// Windows commit room for all managed runs, after leaving a reserve for other programs.
    pub commit_gb: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub id: String,
    pub machine: String,
    pub cores: u32,
    pub memory: u32,
    pub gpu: bool,
    pub end: f64,
    pub memory_from: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Decisions {
    pub starts: Vec<Start>,
    pub preemptions: Vec<Preemption>,
}

impl Decisions {
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty() && self.preemptions.is_empty()
    }
}

#[derive(Debug, PartialEq)]
pub struct Preemption {
    pub cutoff: String,
    pub victims: Vec<String>,
}

type VictimRank = (Priority, (i64, i64, i64));

#[derive(Default)]
struct Release {
    victims: Vec<String>,
    usage: Resources,
    most_protected: Option<VictimRank>,
}

struct Choice {
    computer: usize,
    seconds: f64,
    need: Resources,
    source: String,
    limited: bool,
    release: Release,
}

impl Choice {
    fn better_than(&self, other: &Choice) -> bool {
        // Compare the highest priority (then oldest) job each host would have to lose.
        if let (Some(a), Some(b)) = (self.release.most_protected, other.release.most_protected)
            && a != b
        {
            a > b
        } else if self.release.victims.len() != other.release.victims.len() {
            self.release.victims.len() < other.release.victims.len()
        } else if self.limited != other.limited {
            !self.limited
        } else if self.limited && self.need.memory != other.need.memory {
            self.need.memory > other.need.memory
        } else {
            self.seconds < other.seconds
        }
    }
}

/// Count existing solves exactly as the planner does. A probe may only use leftover capacity.
pub fn probe_fits(state: &State, inputs: &Inputs, count: u32) -> bool {
    let Some(machine) = state.machines.iter().find(|m| m.address.is_none()) else { return false };
    if state.paused {
        return false;
    }
    let mut computer = Computer::new(machine, state.now, inputs);
    for job in state.jobs.iter().filter(|j| j.is_active() && j.machine.as_ref() == Some(&machine.id)) {
        let default = Demand::default();
        let estimate = inputs.jobs.get(&job.id).unwrap_or(&default).estimate(job.gpu);
        computer.active(&mut job.clone(), state.now, estimate, inputs);
    }
    computer.reserve_probes(count, &inputs.mesh_usage);
    computer.probe_fits()
}

pub fn plan_with(state: &mut State, inputs: &Inputs) -> Decisions {
    let now = state.now;
    let mut computers: Vec<_> = state
        .machines
        .iter()
        .filter(|m| !inputs.replay || m.address.is_none() || inputs.replay_helpers.contains(&m.id))
        .map(|m| Computer::new(m, now, inputs))
        .collect();
    let default = Demand::default();
    let mut waiting = Vec::new();
    for job in &mut state.jobs {
        if job.is_active() {
            if let Some(c) = computers.iter_mut().find(|c| Some(&c.machine.id) == job.machine.as_ref()) {
                let demand = inputs.jobs.get(&job.id).unwrap_or(&default);
                c.active(job, now, demand.estimate(job.gpu), inputs);
            }
        } else if job.is_waiting() {
            clear(job);
            job.restart_after = inputs.cutoff_holds.get(&job.id).cloned();
            if job.paused {
                if job.why.is_empty() {
                    job.why = "Paused.".into();
                }
            } else if state.paused {
                job.why = "The queue is paused.".into();
            } else if let Some(cutoff) = &job.restart_after {
                job.why = format!("Restarts after {cutoff}.");
            } else {
                waiting.push(job);
            }
        }
    }
    for computer in &mut computers {
        computer.reserve_probes(inputs.probes, &inputs.mesh_usage);
        computer.count_live_use();
    }
    // Finish a handover before spending the capacity it already claimed.
    let handovers: HashSet<_> = inputs.cutoff_holds.values().collect();
    waiting.sort_by_key(|j| (!handovers.contains(&j.id), j.priority, j.order));
    let mut decisions = Decisions::default();
    for job in waiting {
        let demand = inputs.jobs.get(&job.id).unwrap_or(&default);
        if inputs.probes > 0 && demand.measuring {
            job.why = "Being measured. COMSOL is building the mesh.".into();
            continue;
        }
        if demand.replacing_active {
            job.why = "Waits for the previous run to stop.".into();
            continue;
        }
        let held = handovers.contains(&job.id);
        if held && computers.iter_mut().any(|c| c.handover(job, demand)) {
            continue;
        }

        let mut best: Option<Choice> = None;
        job.why = "No matching computer is available.".into();
        for preempt in [false, true] {
            if preempt && (best.is_some() || job.priority != Priority::Cutoff || held) {
                break;
            }
            for (index, computer) in computers.iter().enumerate() {
                if job.set.machine.as_ref().is_some_and(|id| *id != computer.machine.id) {
                    continue;
                }
                match computer.choose(index, job, demand, preempt) {
                    Ok(choice) if best.as_ref().is_none_or(|old| choice.better_than(old)) => best = Some(choice),
                    Err(why) => job.why = why,
                    _ => {}
                }
            }
        }
        let Some(choice) = best else { continue };
        let computer = &mut computers[choice.computer];
        computer.book(&choice);
        if !choice.release.victims.is_empty() {
            job.why = format!("Waiting for {} to stop.", choice.release.victims.join(", "));
            decisions.preemptions.push(Preemption { cutoff: job.id.clone(), victims: choice.release.victims });
            continue;
        }
        let need = choice.need;
        job.why = format!("Ready. Books {} GB {}.", need.memory, choice.source);
        decisions.starts.push(Start {
            id: job.id.clone(),
            machine: computer.machine.id.clone(),
            cores: need.cores,
            memory: need.memory,
            gpu: need.gpu > 0,
            end: now + choice.seconds,
            memory_from: choice.source,
        });
    }
    decisions
}

fn clear(job: &mut Job) {
    job.machine = None;
    job.start = None;
    job.end = None;
    job.memory = None;
    job.cores = None;
    job.gpu = false;
}

#[cfg(test)]
mod tests;
