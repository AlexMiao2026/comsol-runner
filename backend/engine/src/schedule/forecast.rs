//! A read-only projection. Use the same machine choices as dispatch, without causing a preemption.
use super::{Choice, Computer, Demand, Inputs, Job, Resources, State, computers, hold_reason};
use comsolq_shared::queue::JobState;
use comsolq_shared::queue::progress::Finish;
use std::collections::HashMap;

struct Calendar<'a> {
    computer: Computer<'a>,
    at: f64,
    provisional: bool,
    // Only concurrent reservations need to be retained, ordered by finish time.
    releases: Vec<(Finish, Resources)>,
}

struct Slot {
    at: f64,
    released: usize,
    choice: Choice,
}

impl Calendar<'_> {
    fn reserve_until(&mut self, end: Finish, need: Resources) {
        let i = self.releases.partition_point(|(time, _)| time.at <= end.at);
        self.releases.insert(i, (end, need));
    }

    fn earliest(&mut self, index: usize, job: &Job, demand: &Demand) -> Option<Slot> {
        if job.set.machine.as_ref().is_some_and(|id| id != &self.computer.machine.id) {
            return None;
        }
        let original = self.computer.active;
        let mut at = self.at;
        let mut released = 0;
        let slot = loop {
            if let Ok(choice) = self.computer.choose(index, job, demand, false) {
                break Some(Slot { at, released, choice });
            }
            let Some(&(end, _)) = self.releases.get(released) else { break None };
            at = end.at;
            while let Some(&(time, need)) = self.releases.get(released) {
                if time.at > at {
                    break;
                }
                self.computer.active = self.computer.active.minus(need);
                released += 1;
            }
        };
        self.computer.active = original;
        slot
    }

    fn book(&mut self, slot: Slot, provisional: bool) -> Finish {
        for (released, need) in self.releases.drain(..slot.released) {
            self.computer.active = self.computer.active.minus(need);
            self.provisional |= released.provisional;
        }
        self.at = slot.at;
        self.computer.book(&slot.choice);
        let end = Finish { at: slot.at + slot.choice.seconds, provisional: self.provisional || provisional };
        self.reserve_until(end, slot.choice.need);
        end
    }
}

/// Compute times for the whole queue before selecting a project or batch. Unscheduled runs
/// have no entry. Never write predicted placements or times back into the live queue.
pub fn forecast<'a>(state: &'a State, inputs: &Inputs) -> HashMap<&'a str, Finish> {
    let mut ends = HashMap::new();
    let mut durations = HashMap::<_, (f64, u32)>::new();
    let mut calendars: Vec<_> = computers(&state.machines, state.now, inputs)
        .into_iter()
        .map(|computer| Calendar { computer, at: state.now, provisional: false, releases: Vec::new() })
        .collect();
    let mut waiting = Vec::new();
    for job in state.jobs.iter().filter(|j| !j.is_ended()) {
        let demand = inputs.jobs.get(&job.id);
        if job.is_waiting() {
            if let Some(demand) = demand
                && hold_reason(job, demand, state.paused, inputs.probes).is_none()
            {
                waiting.push((job, demand));
            }
            continue;
        }
        let Some(room) = calendars.iter_mut().find(|c| job.machine.as_ref() == Some(&c.computer.machine.id)) else {
            continue;
        };
        let default = Demand::default();
        let estimate = demand.unwrap_or(&default).estimate(job.gpu);
        let need = room.computer.reserve_active(job, estimate);
        if job.state == JobState::Running
            && !job.paused
            && room.computer.machine.online
            && let Some(end) = job.end.filter(|t| t.is_finite() && *t > state.now)
        {
            let measured = job.percent > 0 && job.start.is_some_and(|start| start < state.now);
            let finish = Finish { at: end, provisional: !measured && estimate.seconds.is_none() };
            ends.insert(job.id.as_str(), finish);
            room.reserve_until(finish, need);
            // Use a live sibling only for the same file, host and resources, after progress starts.
            if measured && let (Some(batch), Some(start), Some(cores)) = (&job.batch, job.start, job.cores) {
                let key = (batch, &job.file, &room.computer.machine.id, cores, job.gpu);
                let (seconds, count) = durations.entry(key).or_default();
                *seconds += end - start;
                *count += 1;
            }
        }
    }
    if waiting.is_empty() {
        return ends;
    }
    for room in &mut calendars {
        room.computer.reserve_probes(inputs.probes, &inputs.mesh_usage);
        room.computer.count_live_use();
    }
    waiting.sort_by_key(|(job, _)| (job.priority, job.order));
    for (job, demand) in waiting {
        let mut best: Option<Slot> = None;
        for (i, room) in calendars.iter_mut().enumerate() {
            if let Some(slot) = room.earliest(i, job, demand)
                && best
                    .as_ref()
                    .is_none_or(|b| slot.at < b.at || (slot.at == b.at && slot.choice.better_than(&b.choice)))
            {
                best = Some(slot);
            }
        }
        if let Some(mut slot) = best {
            let room = &mut calendars[slot.choice.computer];
            let gpu = slot.choice.need.gpu > 0;
            let mut provisional = demand.estimate(gpu).seconds.is_none();
            if provisional && let Some(batch) = &job.batch {
                let key = (batch, &job.file, &room.computer.machine.id, slot.choice.need.cores, gpu);
                if let Some(&(seconds, count)) = durations.get(&key) {
                    slot.choice.seconds = seconds / f64::from(count);
                    provisional = false;
                }
            }
            let end = room.book(slot, provisional);
            ends.insert(job.id.as_str(), end);
        }
    }
    ends
}
