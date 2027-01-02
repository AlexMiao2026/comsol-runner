//! One decision for the queue, previews and dispatch. Only the actor can apply it.
//!
//! ```text
//! waiting jobs in queue order + full budgets -> Next up
//!                             + live room    -> immediate starts or selective Cutoff stops
//! ```

mod forecast;
mod machine;
mod resources;

pub use forecast::forecast;

use crate::memory::Estimate;
use comsolq_shared::State;
use comsolq_shared::python::{PythonEnvironment, PythonJob};
use comsolq_shared::queue::{Candidate, Hold, Job, Priority};
use machine::Computer;
use resources::Resources;
use std::collections::{BTreeMap, HashMap, HashSet};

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
    pub python: Option<PythonJob>,
    pub cpu: Estimate,
    pub gpu: Estimate,
    /// Only hosts with comparable completed runs override the cold estimate.
    pub by_machine: HashMap<String, [Estimate; 2]>,
    /// A script's minimum in GB.
    pub minimum: u32,
    pub gpu_failed: bool,
    pub last_failure: Option<String>,
    pub replacing_active: bool,
    pub measuring: bool,
}

impl Demand {
    pub fn estimate(&self, machine: &str, gpu: bool) -> &Estimate {
        match self.by_machine.get(machine) {
            Some(pair) => &pair[usize::from(gpu)],
            None if gpu => &self.gpu,
            None => &self.cpu,
        }
    }
}

#[derive(Clone, Default)]
pub struct Limits {
    /// Available to all managed runs together, excluding other programs.
    pub gpu_gb: Option<f64>,
    /// Windows commit room for all managed runs, after leaving a reserve for other programs.
    pub commit_gb: Option<f64>,
    pub commit_unavailable: bool,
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
    source: machine::Booking,
    limited: bool,
    uses_pinned_host: bool,
    repeats_failure: bool,
    python_slots: u32,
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
        } else if self.uses_pinned_host != other.uses_pinned_host {
            !self.uses_pinned_host
        } else if self.limited != other.limited {
            !self.limited
        } else if self.limited && self.need.memory != other.need.memory {
            self.need.memory > other.need.memory
        } else if self.repeats_failure != other.repeats_failure {
            !self.repeats_failure
        } else {
            self.seconds < other.seconds || (self.seconds == other.seconds && self.python_slots > other.python_slots)
        }
    }
}

/// Probes reserve their fixed allowance until their worker exits.
pub fn probe_booking(count: u32) -> u32 {
    count.saturating_mul((crate::runs::worker::size::MEMORY_MB / 1024) as u32)
}

/// Count existing solves exactly as the planner does. A probe may only use leftover capacity.
pub fn probe_fits(state: &State, inputs: &Inputs, count: u32) -> bool {
    let Some(machine) = state.machines.iter().find(|m| m.address.is_none()) else { return false };
    if state.paused {
        return false;
    }
    let mut computer = Computer::new(machine, inputs, None);
    for job in state.jobs.iter().filter(|j| j.is_active() && j.machine.as_ref() == Some(&machine.id)) {
        let default = Demand::default();
        let estimate = inputs.jobs.get(&job.id).unwrap_or(&default).estimate(&machine.id, job.gpu);
        computer.active(&mut job.clone(), state.now, estimate, inputs);
    }
    computer.reserve_probes(count, &inputs.mesh_usage);
    computer.probe_fits()
}

/// Old and example jobs have no checked inputs. Keep them visible without reserving a slot.
pub fn plan_checked(state: &mut State, inputs: &Inputs) -> Decisions {
    plan(state, inputs, None)
}

/// For simulated queues with a default estimate for jobs without measurements.
pub fn plan_with(state: &mut State, inputs: &Inputs) -> Decisions {
    plan(state, inputs, Some(&Demand::default()))
}

fn computers<'a>(
    machines: &'a [comsolq_shared::settings::Machine],
    environments: &'a BTreeMap<String, Vec<PythonEnvironment>>,
    inputs: &Inputs,
) -> Vec<Computer<'a>> {
    machines
        .iter()
        .filter(|m| !inputs.replay || m.address.is_none() || inputs.replay_helpers.contains(&m.id))
        .map(|m| Computer::new(m, inputs, environments.get(&m.id).map(Vec::as_slice)))
        .collect()
}

// A later fixed run should still get its computer when Auto has a choice. This is a preference,
// not a booking. If no other computer can run Auto, the two jobs can take turns.
fn remember_target(rooms: &mut [Computer], job: &Job) {
    if let (Some(experiment), Some(target)) = (&job.experiment, &job.set.machine)
        && let Some(room) = rooms.iter_mut().find(|room| room.machine.id == *target)
    {
        room.pinned.insert(experiment.id.clone());
    }
}

fn hold_reason(job: &Job, demand: &Demand, paused: bool, probes: u32) -> Option<String> {
    if job.paused {
        Some(if job.why.is_empty() { "Paused.".into() } else { job.why.clone() })
    } else if paused {
        Some("The queue is paused.".into())
    } else if let Some(cutoff) = &job.restart_after {
        Some(format!("Restarts after {cutoff}."))
    } else if probes > 0 && demand.measuring {
        Some("Being measured. COMSOL is building the mesh.".into())
    } else if demand.replacing_active {
        Some("Waits for the previous run to stop.".into())
    } else {
        None
    }
}

fn plan(state: &mut State, inputs: &Inputs, default: Option<&Demand>) -> Decisions {
    state.next_up.clear();
    if inputs.jobs.is_empty() && default.is_none() {
        return Decisions::default();
    }
    let now = state.now;
    let mut live = computers(&state.machines, &state.python_environments, inputs);
    let mut waiting = Vec::new();
    for job in &mut state.jobs {
        job.holds.clear();
        if job.is_ended() {
            continue;
        }
        let Some(demand) = inputs.jobs.get(&job.id).or(default) else { continue };
        if job.is_active() {
            if let Some(c) = live.iter_mut().find(|c| Some(&c.machine.id) == job.machine.as_ref()) {
                c.active(job, now, demand.estimate(&c.machine.id, job.gpu), inputs);
            }
        } else if job.is_waiting() {
            clear(job);
            job.restart_after = inputs.cutoff_holds.get(&job.id).cloned();
            if let Some(reason) = hold_reason(job, demand, state.paused, inputs.probes) {
                job.why = reason;
            } else {
                remember_target(&mut live, job);
                waiting.push((job, demand));
            }
        }
    }
    if waiting.is_empty() {
        return Decisions::default();
    }
    waiting.sort_by_key(|(job, _)| (job.priority, job.order));
    next_up(&waiting, computers(&state.machines, &state.python_environments, inputs), &mut state.next_up);
    for computer in &mut live {
        computer.reserve_probes(inputs.probes, &inputs.mesh_usage);
        computer.count_live_use();
    }
    // Finish a handover before spending the capacity it already claimed.
    let handovers: HashSet<_> = inputs.cutoff_holds.values().collect();
    if !handovers.is_empty() {
        waiting.sort_by_key(|(job, _)| !handovers.contains(&job.id));
    }
    let mut decisions = Decisions::default();
    for (job, demand) in waiting {
        let held = handovers.contains(&job.id);
        if held && live.iter_mut().any(|c| c.handover(job, demand)) {
            continue;
        }

        let allow_stops = !held && job.priority == Priority::Cutoff;
        let mut holds = std::mem::take(&mut job.holds);
        let Some(choice) = find_choice(&live, job, demand, allow_stops, Some(&mut holds)) else {
            holds.sort_unstable_by(|a, b| a.key().cmp(&b.key()));
            job.why = match holds.first() {
                Some(hold) => {
                    let name =
                        live.iter().find(|c| c.machine.id == hold.machine).map_or(&hold.machine, |c| &c.machine.name);
                    hold.reason.summary(name)
                }
                None => "No matching computer is available.".into(),
            };
            job.holds = holds;
            continue;
        };
        let computer = &mut live[choice.computer];
        computer.book_live(job, &choice);
        if !choice.release.victims.is_empty() {
            job.why = format!("Waiting for {} to stop.", choice.release.victims.join(", "));
            decisions.preemptions.push(Preemption { cutoff: job.id.clone(), victims: choice.release.victims });
            continue;
        }
        let need = choice.need;
        let source = choice.source.description(demand.estimate(&computer.machine.id, need.gpu > 0));
        job.why = format!("Ready. Books {} GB {source}.", need.memory);
        decisions.starts.push(Start {
            id: job.id.clone(),
            machine: computer.machine.id.clone(),
            cores: need.cores,
            memory: need.memory,
            gpu: need.gpu > 0,
            end: now + choice.seconds,
            memory_from: source,
        });
    }
    decisions
}

/// Spend each computer's budget once, without active runs, probes or Cutoff stops.
fn next_up(waiting: &[(&mut Job, &Demand)], mut rooms: Vec<Computer>, group: &mut Vec<Candidate>) {
    rooms.retain(Computer::has_room);
    for (job, _) in waiting {
        remember_target(&mut rooms, job);
    }
    for (job, demand) in waiting {
        if rooms.is_empty() {
            break;
        }
        let Some(choice) = choose(&rooms, job, demand, false) else { continue };
        let room = &mut rooms[choice.computer];
        room.book(job, &choice);
        group.push(Candidate {
            id: job.id.clone(),
            machine: room.machine.id.clone(),
            cores: choice.need.cores,
            memory: choice.need.memory,
            gpu: choice.need.gpu > 0,
        });
        if !room.has_room() {
            rooms.remove(choice.computer);
        }
    }
}

fn choose(computers: &[Computer], job: &Job, demand: &Demand, allow_stops: bool) -> Option<Choice> {
    find_choice(computers, job, demand, allow_stops, None)
}

fn find_choice(
    computers: &[Computer],
    job: &Job,
    demand: &Demand,
    allow_stops: bool,
    mut holds: Option<&mut Vec<Hold>>,
) -> Option<Choice> {
    let mut best: Option<Choice> = None;
    for preempt in [false, true] {
        if preempt && (!allow_stops || best.is_some()) {
            break;
        }
        for (index, computer) in computers.iter().enumerate() {
            if job.set.machine.as_ref().is_some_and(|id| *id != computer.machine.id) {
                continue;
            }
            match computer.choose(index, job, demand, preempt) {
                Ok(choice) if best.as_ref().is_none_or(|old| choice.better_than(old)) => best = Some(choice),
                Err(failures) if !preempt && best.is_none() => {
                    if let Some(list) = &mut holds {
                        computer.holds(failures, list);
                    }
                }
                _ => {}
            }
        }
    }
    best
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
