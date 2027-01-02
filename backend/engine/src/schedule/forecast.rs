//! A read-only projection. Use dispatch choices without causing a preemption.
use super::{
    Computer, Demand, Estimate, Inputs, Job, Resources, State, choose, computers, hold_reason, remember_target,
};
use comsolq_shared::queue::progress::Finish;
use comsolq_shared::queue::{Gpu, JobState};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};

struct Reservation {
    end: Finish,
    computer: usize,
    need: Resources,
    experiment: Option<String>,
}

#[derive(Clone, Copy, Default)]
struct Uncertainty {
    released: bool,
    // An ongoing provisional run on another computer might have finished sooner.
    first_booking: Option<f64>,
}

impl Uncertainty {
    fn affects_choice(&self, now: f64) -> bool {
        self.released || self.first_booking.is_some_and(|at| at < now)
    }
}

// Only concurrent runs appear here. Keep the next release at the end for a cheap pop.
#[derive(Default)]
struct Calendar(Vec<Reservation>);

impl Calendar {
    /// Even after all known ends, paused or untimed work and probes still occupy their places.
    /// Drop impossible requests once so that unrelated releases never cause a retry.
    fn possible(
        &self,
        rooms: &mut [Computer],
        waiting: &[(&Job, &Demand)],
        ready: &mut BinaryHeap<Reverse<usize>>,
    ) -> Vec<Resources> {
        let saved: Vec<_> = rooms.iter().map(|room| room.active).collect();
        for run in self.0.iter().rev() {
            let room = &mut rooms[run.computer];
            room.active = room.active.minus(run.need);
            if let Some(id) = &run.experiment {
                room.experiments.remove(id);
            }
        }
        ready.retain(|&Reverse(i)| {
            let (job, demand) = waiting[i];
            choose(rooms, job, demand, false).is_some()
        });
        for run in &self.0 {
            if let Some(id) = &run.experiment {
                rooms[run.computer].experiments.insert(id.clone());
            }
        }
        rooms.iter_mut().zip(saved).map(|(room, active)| std::mem::replace(&mut room.active, active)).collect()
    }

    fn book(&mut self, end: Finish, computer: usize, need: Resources, job: &Job) {
        let i = self.0.partition_point(|run| run.end.at > end.at);
        let experiment = job.experiment.as_ref().map(|e| e.id.clone());
        self.0.insert(i, Reservation { end, computer, need, experiment });
    }

    fn advance(&mut self, rooms: &mut [Computer], uncertainty: &mut [Uncertainty]) -> Option<f64> {
        let at = self.0.last()?.end.at;
        while self.0.last().is_some_and(|run| run.end.at == at) {
            let run = self.0.pop().unwrap();
            let room = &mut rooms[run.computer];
            room.active = room.active.minus(run.need);
            if let Some(id) = &run.experiment {
                room.experiments.remove(id);
            }
            uncertainty[run.computer].released |= run.end.provisional;
        }
        Some(at)
    }
}

/// A different release time can send a flexible job to another computer and delay
/// work there. Carry that uncertainty only between computers that could take this job.
fn share_uncertainty(
    rooms: &mut [Computer],
    permanent: &[Resources],
    uncertainty: &mut [Uncertainty],
    now: f64,
    job: &Job,
    demand: &Demand,
) {
    if rooms.len() < 2 || job.set.machine.is_some() || !uncertainty.iter().any(|risk| risk.affects_choice(now)) {
        return;
    }
    let mut eligible = Vec::new();
    for (i, room) in rooms.iter_mut().enumerate() {
        let active = std::mem::replace(&mut room.active, permanent[i]);
        if room.choose(i, job, demand, false).is_ok() {
            eligible.push(i);
        }
        room.active = active;
    }
    if eligible.iter().any(|&i| uncertainty[i].affects_choice(now)) {
        for i in eligible {
            uncertainty[i].released = true;
        }
    }
}

/// Once a request fails, no later job needing the same resources can fit before a release.
/// Link those jobs in dispatch order. Durations influence the winning choice, never whether
/// a choice exists. Each job still gets its own CPU and GPU comparison when it reaches the head.
fn group_requests(
    waiting: &[(&Job, &Demand)],
    inputs: &Inputs,
    rooms: &[Computer],
) -> (BinaryHeap<Reverse<usize>>, Vec<Option<usize>>) {
    let mut heads = HashMap::new();
    let mut next = vec![None; waiting.len()];
    // Fixed pairs already fall into different machine groups. Only possible conflicts need their own group.
    let mut separate: HashSet<_> = rooms.iter().flat_map(|room| room.experiments.iter()).collect();
    let mut seen = HashMap::new();
    for (job, _) in waiting {
        let Some(experiment) = &job.experiment else { continue };
        let automatic = job.set.machine.is_none();
        if let Some(previous) = seen.insert(&experiment.id, automatic)
            && (automatic || previous)
        {
            separate.insert(&experiment.id);
        }
    }
    let check_commit = inputs.machines.values().any(|limits| limits.commit_gb.is_some() || limits.commit_unavailable);
    let memory = |e: &Estimate| (e.gb, e.needed_gb, check_commit.then_some(e.retry_commit_gb.to_bits()));
    for (i, &(job, demand)) in waiting.iter().enumerate().rev() {
        let gpu = job.can_use_gpu && job.set.gpu != Some(Gpu::Off) && !demand.gpu_failed;
        let key = (
            job.experiment.as_ref().map(|e| &e.id).filter(|id| separate.contains(id)),
            job.set.machine.as_deref(),
            job.set.cores,
            job.set.memory,
            demand.python.as_ref().map(|p| (&p.environment, &p.requires)),
            demand.minimum,
            rooms
                .iter()
                .filter_map(|room| {
                    let id = &room.machine.id;
                    demand.by_machine.get(id).map(|[cpu, card]| (id, memory(cpu), memory(card), card.gpu_gb.to_bits()))
                })
                .collect::<Vec<_>>(),
            (job.set.gpu != Some(Gpu::On)).then(|| memory(&demand.cpu)),
            gpu.then(|| (memory(&demand.gpu), demand.gpu.gpu_gb.to_bits())),
        );
        next[i] = heads.insert(key, i);
    }
    (heads.into_values().map(Reverse).collect(), next)
}

/// Compute times for the whole queue before selecting a project or batch. Unscheduled runs
/// have no entry. Never write predicted placements or times back into the live queue.
pub fn forecast<'a>(state: &'a State, inputs: &Inputs) -> HashMap<&'a str, Finish> {
    let mut ends = HashMap::new();
    let mut durations = HashMap::<_, (f64, u32)>::new();
    let mut rooms = computers(&state.machines, &state.python_environments, inputs);
    let mut uncertainty = vec![Uncertainty::default(); rooms.len()];
    let mut calendar = Calendar::default();
    let mut waiting = Vec::new();
    for job in state.jobs.iter().filter(|j| !j.is_ended()) {
        let demand = inputs.jobs.get(&job.id);
        if job.is_waiting() {
            if let Some(demand) = demand
                && !inputs.cutoff_holds.contains_key(&job.id)
                && hold_reason(job, demand, state.paused, inputs.probes).is_none()
            {
                remember_target(&mut rooms, job);
                waiting.push((job, demand));
            }
            continue;
        }
        let Some(index) = rooms.iter().position(|c| job.machine.as_ref() == Some(&c.machine.id)) else {
            continue;
        };
        let room = &mut rooms[index];
        let default = Demand::default();
        let estimate = demand.unwrap_or(&default).estimate(&room.machine.id, job.gpu);
        if inputs.cutoff_holds.contains_key(&job.id) {
            // Keep the handover booking. Only a confirmed stop can free this capacity.
            room.active(&mut job.clone(), state.now, estimate, inputs);
            continue;
        }
        let need = room.reserve_active(job, estimate);
        if job.state == JobState::Running
            && !job.paused
            && room.machine.online
            && let Some(end) = job.end.filter(|t| t.is_finite() && *t > state.now)
        {
            let measured = job.percent > 0 && job.start.is_some_and(|start| start < state.now);
            let finish = Finish { at: end, provisional: !measured && estimate.seconds.is_none() };
            if finish.provisional {
                uncertainty[index].first_booking = Some(state.now);
            }
            ends.insert(job.id.as_str(), finish);
            calendar.book(finish, index, need, job);
            // Use a live sibling only for the same file, host and resources, after progress starts.
            if measured && let (Some(batch), Some(start), Some(cores)) = (&job.batch, job.start, job.cores) {
                let key = (batch, &job.file, &room.machine.id, cores, job.gpu);
                let (seconds, count) = durations.entry(key).or_default();
                *seconds += end - start;
                *count += 1;
            }
        }
    }
    if waiting.is_empty() {
        return ends;
    }
    for room in &mut rooms {
        room.reserve_probes(inputs.probes, &inputs.mesh_usage);
        room.count_live_use();
    }
    let handovers: HashSet<_> = inputs.cutoff_holds.values().collect();
    waiting.sort_by_key(|(job, _)| (!handovers.contains(&job.id), job.priority, job.order));
    if !handovers.is_empty() {
        waiting.retain(|&(job, demand)| {
            !handovers.contains(&job.id) || !rooms.iter_mut().any(|room| room.handover(&mut job.clone(), demand))
        });
    }

    let (mut ready, next) = group_requests(&waiting, inputs, &rooms);
    let permanent = calendar.possible(&mut rooms, &waiting, &mut ready);
    // A few idle cores can be too few for *any* request. Count groups by minimum cores
    // so that distinct memory readings do not cause a scan of the queue at every release.
    let mut sizes = BTreeMap::new();
    for &Reverse(i) in &ready {
        *sizes.entry(waiting[i].0.set.cores.unwrap_or(1)).or_insert(0usize) += 1;
    }
    // Distinct memory or device limits can still block many groups repeatedly. Keep
    // failed searches linear in the queue length and leave unplaced work without an ETA.
    let mut retries = waiting.len().saturating_mul(32);
    let mut blocked = Vec::new();
    let mut now = state.now;
    loop {
        while let Some((&cores, _)) = sizes.first_key_value()
            && rooms
                .iter()
                .any(|room| room.has_room() && room.machine.core_limit.saturating_sub(room.active.cores) >= cores)
            && let Some(Reverse(i)) = ready.pop()
        {
            let (job, demand) = waiting[i];
            let Some(mut choice) = choose(&rooms, job, demand, false) else {
                if retries == 0 {
                    return ends;
                }
                retries -= 1;
                blocked.push(Reverse(i));
                continue;
            };
            share_uncertainty(&mut rooms, &permanent, &mut uncertainty, now, job, demand);
            let index = choice.computer;
            let room = &mut rooms[index];
            let gpu = choice.need.gpu > 0;
            let mut fallback = demand.estimate(&room.machine.id, gpu).seconds.is_none();
            if fallback && let Some(batch) = &job.batch {
                let key = (batch, &job.file, &room.machine.id, choice.need.cores, gpu);
                if let Some(&(seconds, count)) = durations.get(&key) {
                    choice.seconds = seconds / f64::from(count);
                    fallback = false;
                }
            }
            room.book(job, &choice);
            let end = Finish { at: now + choice.seconds, provisional: uncertainty[index].released || fallback };
            if fallback {
                uncertainty[index].first_booking.get_or_insert(now);
            }
            ends.insert(job.id.as_str(), end);
            calendar.book(end, index, choice.need, job);
            if let Some(j) = next[i] {
                ready.push(Reverse(j));
            } else {
                let cores = job.set.cores.unwrap_or(1);
                let groups = sizes.get_mut(&cores).unwrap();
                *groups -= 1;
                if *groups == 0 {
                    sizes.remove(&cores);
                }
            }
        }
        ready.extend(blocked.drain(..));
        if ready.is_empty() {
            break;
        }
        let Some(at) = calendar.advance(&mut rooms, &mut uncertainty) else { break };
        now = at;
    }
    ends
}
