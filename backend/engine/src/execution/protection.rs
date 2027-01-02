//! The two limits are independent. Windows commit includes GPU allocations.
//! The RAM booking only includes the part that uses system memory.

use super::{Active, Workers, checks::Checks, record};
use crate::{
    operations::MemoryError,
    settings::{self, Computer},
    shared::Result,
};
use comsolq_engine::{
    memory::{self, Decision, Pressure, Room},
    runs::worker::{self, Control},
    schedule::{Inputs, Limits, Start},
};
use comsolq_shared::{
    State,
    queue::{InUse, Job},
    settings::{Machine, Ram, Usage, Utilization, recent},
};
use rusqlite::{Connection, params};

const GB: u64 = 1024;
fn gb(mb: u64) -> f64 {
    mb as f64 / GB as f64
}

#[derive(Default)]
pub(super) struct Budget {
    commit: Option<u64>,
    early_free: u64,
    available: u64,
    probes: u64,
    pressure: Option<Pressure>,
}

impl Budget {
    pub fn start_cap(&self, booked: u32) -> Option<u64> {
        self.commit.map(|_| self.early_free + u64::from(booked) * GB)
    }
}

impl Workers {
    pub fn busy(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn account(&mut self, state: &mut State, inputs: &mut Inputs, computer: &Computer) {
        self.gpu_now = computer.gpu_used_mb;
        self.budgets.clear();
        inputs.machines.clear();
        inputs.replay_helpers.clear();
        for machine in &mut state.machines {
            machine.ram = None;
            machine.cpu_load = None;
            machine.gpu_load = None;
            let local = machine.address.is_none();
            let sample = self.samples.get(&machine.id);
            if !local {
                machine.online &= recent(state.now, machine.last_seen)
                    && sample.is_some()
                    && self
                        .links
                        .get(&machine.id)
                        .and_then(|link| link.peer())
                        .is_some_and(|peer| peer.replay() == inputs.replay);
                if machine.online && inputs.replay {
                    inputs.replay_helpers.insert(machine.id.clone());
                }
            }
            let mut committed = 0;
            let mut probes = 0;
            machine.ours = Usage::default();
            if local {
                machine.ours = Usage { cores: inputs.mesh_usage.cores, memory: gb(inputs.mesh_usage.memory_mb) };
                committed = inputs.mesh_usage.reserved_mb.unwrap_or(0);
                probes = u64::from(inputs.probes) * worker::size::MEMORY_MB;
            }
            machine.gpu_in_use = false;
            let mut gpu = 0;
            for active in self.active.values() {
                let monitor = &active.monitor;
                if monitor.machine != machine.id {
                    continue;
                }
                let Some(job) = state.jobs.iter_mut().find(|j| j.id == monitor.id && j.is_active()) else { continue };
                machine.gpu_in_use |= job.gpu;
                if let Some(reason) = &monitor.unconfirmed {
                    job.warning = super::events::confirmation(reason, active.stop.is_some() || monitor.pressure_stop);
                }
                job.paused = monitor.frozen_at.is_some();
                if job.paused {
                    job.stage = "Paused to protect memory".into();
                    job.end = None;
                } else if job.stage == "Paused to protect memory" {
                    job.stage.clear();
                }
                if !monitor.fresh() || (monitor.remote && !machine.online) {
                    job.in_use = None;
                    continue;
                }
                if let Some(sample) = &monitor.sample {
                    let memory = gb(sample.memory_mb);
                    job.in_use = Some(InUse { cores: sample.cores, memory });
                    machine.ours.cores += sample.cores;
                    machine.ours.memory += memory;
                    committed += sample.reserved_mb.unwrap_or(0);
                    gpu += monitor.gpu_used.unwrap_or(0);
                    if let Some(demand) = inputs.jobs.get_mut(&job.id) {
                        let estimate = if job.gpu { &mut demand.gpu } else { &mut demand.cpu };
                        let beyond = gb(sample.reserved_mb.unwrap_or(0)) - f64::from(job.memory.unwrap_or(0));
                        estimate.extra_reserved_gb = estimate.extra_reserved_gb.max(beyond);
                    }
                }
            }
            let at_ms = if local { computer.measured_at } else { (machine.last_seen * 1000.).round() as i64 };
            let (ram_mb, usage, free, total_commit, gpu_free) = if local {
                machine.gpu_load = computer.gpu_load;
                (
                    f64::from(computer.memory_mb),
                    computer.in_use(),
                    worker::commit_free_mb(),
                    worker::commit_total_mb(),
                    computer.gpu_free_mb,
                )
            } else {
                let total = machine.others;
                machine.others.cores = (total.cores - machine.ours.cores).max(0.);
                machine.others.memory = (total.memory - machine.ours.memory).max(0.);
                let Some(sample) = sample.filter(|_| machine.online) else { continue };
                machine.gpu_load = sample.gpu_load_at(at_ms);
                (
                    f64::from(machine.memory) * GB as f64,
                    total,
                    sample.commit_free_mb,
                    sample.commit_total_mb,
                    sample.gpu_free_mb,
                )
            };
            // Use the whole-system sample before splitting off the runner's own worker estimates.
            let cores = if local { computer.cores } else { machine.cores };
            let percent = usage.cores / f64::from(cores) * 100.;
            if (0.0..=100.).contains(&percent) {
                machine.cpu_load = Some(Utilization { at_ms, percent });
            }
            let room = free.map(|n| (n + committed).saturating_sub(4 * GB));
            let ram_free = ram_mb - usage.memory * GB as f64;
            let mut fraction = ram_free / ram_mb;
            if let Some((left, total)) = free.zip(total_commit).filter(|(_, t)| *t > 0) {
                fraction = fraction.min(left as f64 / total as f64);
            }
            let pressure = memory::pressure(fraction, 1.);
            let total_mb = if local { computer.memory_mb } else { machine.memory_mb };
            let used_mb = (usage.memory * GB as f64).round() as u32;
            if total_mb > 0 && used_mb <= total_mb {
                machine.ram = Some(Ram { at_ms, used_mb, total_mb, pressure });
            }
            inputs.machines.insert(
                machine.id.clone(),
                Limits {
                    commit_gb: if pressure == Pressure::Normal { room.map(gb) } else { Some(0.) },
                    gpu_gb: gpu_free.map(|n| gb(n + gpu)),
                },
            );
            let ram = (ram_free + machine.ours.memory * GB as f64).max(0.) as u64;
            // A solve may reclaim measurement slots. A probe must never cause a solve to be requeued.
            self.budgets.insert(
                machine.id.clone(),
                Budget {
                    available: ram.min(u64::from(machine.memory_limit) * GB),
                    probes,
                    commit: room,
                    pressure: Some(pressure),
                    early_free: 0,
                },
            );
        }
        settings::update_usage(&mut state.machines, computer);
    }

    /// All starts in this dispatch are included, even before the workers send their first sample.
    pub fn caps(&mut self, state: &State, starts: &[Start]) {
        for (id, budget) in &mut self.budgets {
            let Some(commit) = budget.commit else { continue };
            let commit = commit.saturating_sub(budget.probes);
            let mut bookings = Vec::new();
            let mut extra = 0;
            for (attempt, worker) in &self.active {
                let monitor = &worker.monitor;
                if &monitor.machine != id {
                    continue;
                }
                let Some(job) = state.jobs.iter().find(|j| j.id == monitor.id) else { continue };
                let card = monitor.gpu_used.unwrap_or(0);
                extra += card;
                let mb = u64::from(job.memory.unwrap_or(0)) * GB + card;
                bookings.push((Some(*attempt), mb));
            }
            bookings.extend(starts.iter().filter(|s| &s.machine == id).map(|s| (None, u64::from(s.memory) * GB)));
            let total = bookings.iter().map(|(_, n)| n).sum::<u64>();
            budget.early_free = commit.saturating_sub(total);
            let available = commit.min(budget.available.saturating_sub(budget.probes) + extra);
            let booked: Vec<_> = bookings.iter().map(|(_, n)| *n).collect();
            let share = memory::caps(available, &booked).unwrap_or(booked);
            for ((attempt, mb), late) in bookings.into_iter().zip(share) {
                let Some(active) = attempt.and_then(|a| self.active.get_mut(&a)) else { continue };
                let m = &mut active.monitor;
                if active.stop.is_some()
                    || m.collecting
                    || m.pressure_stop
                    || !m.fresh()
                    || (m.sample.is_none() && m.cap.is_none())
                {
                    continue;
                }
                let cap = if m.share_memory() { late } else { mb + budget.early_free };
                if m.cap.is_none_or(|n| n > cap || cap - n >= 16 || n < mb) {
                    let _ = active.controls.send(Control::Cap(cap));
                    m.cap = Some(cap);
                }
            }
        }
    }

    /// Do one preemption at a time. Keep it booked until confirmed ended.
    pub fn protect(&mut self, db: &mut Connection, state: &State, inputs: &Inputs) -> Result<bool> {
        let mut changed = false;
        if !self.active.is_empty() {
            for machine in state.machines.iter().filter(|m| m.online) {
                changed |= self.protect_machine(db, state, inputs, machine)?;
            }
        }
        Ok(changed)
    }

    fn protect_machine(
        &mut self,
        db: &mut Connection,
        state: &State,
        inputs: &Inputs,
        machine: &Machine,
    ) -> Result<bool> {
        let Some(budget) = self.budgets.get(&machine.id) else { return Ok(false) };
        if self.active.values().any(|a| a.monitor.machine == machine.id && a.monitor.pressure_stop) {
            return Ok(false);
        }
        if let Some((&attempt, active)) = self.active.iter_mut().find(|(_, a)| {
            a.monitor.machine == machine.id
                && a.monitor.fresh()
                && a.monitor.protection_error
                && !a.monitor.collecting
                && a.stop.is_none()
        }) {
            active.end_for_memory(db, attempt, "The system could not apply memory protection.")?;
            return Ok(true);
        }
        let pressure = budget.pressure.unwrap_or(Pressure::Normal);
        let live: Vec<_> = state
            .jobs
            .iter()
            .filter(|j| {
                j.is_active()
                    && j.machine.as_ref() == Some(&machine.id)
                    && self.active.values().any(|a| a.monitor.id == j.id)
            })
            .collect();
        let total: u32 = live.iter().filter_map(|j| j.memory).sum();
        let running = live.iter().filter(|j| !j.paused).count();
        let available = (budget.available / GB) as u32;
        if matches!(pressure, Pressure::Freeze | Pressure::Stop) {
            let jobs: Vec<_> = live
                .iter()
                .filter(|j| {
                    self.active.values().any(|a| {
                        a.monitor.id == j.id
                            && a.stop.is_none()
                            && !a.monitor.collecting
                            && a.monitor.sample.is_some()
                            && a.monitor.fresh()
                    })
                })
                .map(|j| (*j).clone())
                .collect();
            if let Some(job) = memory::newest_low_priority(&jobs, &machine.id)
                && let Some((&attempt, active)) = self.active.iter_mut().find(|(_, a)| a.monitor.id == job.id)
            {
                if pressure == Pressure::Stop {
                    active.end_for_memory(db, attempt, "Less than 3% of memory is free.")?;
                } else {
                    active.freeze(true);
                }
            }
            return Ok(false);
        }
        for (&attempt, active) in &mut self.active {
            let m = &active.monitor;
            if m.machine != machine.id || !m.fresh() || active.stop.is_some() || m.collecting {
                continue;
            }
            let Some(job) = live.iter().find(|j| j.id == m.id) else { continue };
            let Some(demand) = inputs.jobs.get(&job.id) else { continue };
            let Some(booked) = job.memory else { continue };
            let floor = job
                .set
                .memory
                .unwrap_or_else(|| {
                    let estimate = if job.gpu { &demand.gpu } else { &demand.cpu };
                    if estimate.seconds.is_some() { estimate.gb.min(booked) } else { 0 }
                })
                .max(demand.minimum);
            let here = available.saturating_sub(total - booked).max(booked);
            let largest =
                state.machines.iter().map(|m| m.memory_limit).max().unwrap_or(machine.memory_limit).max(booked);
            let room = Room { here, largest, floor, starts_here: m.starts };
            let other_running = running > usize::from(!job.paused);
            if active.evaluate(
                db,
                attempt,
                job,
                room,
                other_running,
                pressure == Pressure::Normal && total <= available,
            )? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Active {
    fn freeze(&mut self, on: bool) {
        let m = &mut self.monitor;
        let Some(sample) = &m.sample else { return };
        if m.freeze.unwrap_or(sample.frozen) != on {
            let _ = self.controls.send(Control::Freeze(on));
            m.freeze = Some(on);
        }
    }

    fn end_for_memory(&mut self, db: &mut Connection, attempt: i64, why: &str) -> Result<()> {
        self.request_stop(db, attempt, why, why)
    }

    fn request_stop(&mut self, db: &mut Connection, attempt: i64, reason: &str, message: &str) -> Result<()> {
        let tx = db.transaction()?;
        if tx.execute(
            "UPDATE run_control SET pressure_stop=? WHERE attempt_id=? AND pressure_stop IS NULL",
            params![reason, attempt],
        )? > 0
        {
            record(&tx, &self.monitor.id, "memory", &format!("{} {message}", self.monitor.id))?;
            tx.commit()?;
            self.monitor.pressure_stop = true;
            let _ = self.controls.send(Control::Kill);
        }
        Ok(())
    }

    fn evaluate(
        &mut self,
        db: &mut Connection,
        attempt: i64,
        job: &Job,
        room: Room,
        others: bool,
        fit: bool,
    ) -> Result<bool> {
        let m = &self.monitor;
        let booked = job.memory.unwrap();
        let Some(sample) = &m.sample else { return Ok(false) };
        let gpu = m.gpu_used.unwrap_or(0);
        let used_mb = sample.memory_mb.max(sample.reserved_mb.unwrap_or(0).saturating_sub(gpu));
        let used = gb(used_mb);
        let cap = sample.cap_mb.map(|n| gb(n.saturating_sub(gpu))).unwrap_or(f64::from(room.here));
        if job.paused || m.freeze == Some(true) {
            if job.paused && (fit || !others) && (!others || used < cap * 0.9) {
                self.freeze(false);
            }
            return Ok(false);
        }
        let (decision, source, observed) = if let Some((ram, source)) = m.measured {
            let observed = gb(ram).max(used);
            let decision = if job.set.memory.is_some() && observed <= f64::from(room.floor) {
                Decision::Book(room.floor)
            } else {
                room.measured(observed, sample.reserved_mb.is_none())
            };
            (decision, source, observed)
        } else {
            (room.watching(booked, used, cap, m.share_memory() && others), "current use", used)
        };
        let freeze = matches!(decision, Decision::Freeze(_));
        let new = match decision {
            Decision::TooLarge => {
                let failure = MemoryError::TooLarge {
                    earlier: false,
                    request_mb: db
                        .query_row(
                            "SELECT min(request_mb,coalesce(request_ram_mb,request_mb)) FROM attempt WHERE id=?",
                            [attempt],
                            |r| r.get::<_, Option<i64>>(0),
                        )?
                        .map(u64::try_from)
                        .transpose()?,
                    observed_mb: used_mb.max(m.measured.map_or(0, |(mb, _)| mb)),
                    limit_gb: room.largest,
                };
                self.request_stop(db, attempt, &serde_json::to_string(&failure)?, &failure.message_for(m.python))?;
                return Ok(true);
            }
            Decision::Retry { .. } => {
                self.end_for_memory(
                    db,
                    attempt,
                    &format!("Needs {observed:.1} GB from {source}, but only {} GB are free.", room.here),
                )?;
                return Ok(true);
            }
            Decision::Freeze(n) => n.min(room.largest),
            Decision::Book(n) => n,
        };
        let mut changed = false;
        if new != booked {
            let tx = db.transaction()?;
            let why = format!("from {source} ({observed:.1} GB)");
            tx.execute(
                "UPDATE attempt SET memory_mb=?1,memory_from=?2,
              memory_most_mb=CASE WHEN memory_most_mb>=?1 THEN memory_most_mb END WHERE id=?3 AND ended_at IS NULL",
                params![i64::from(new) * 1024, why, attempt],
            )?;
            // Bookings grow in whole GB. A single extra unit needs no warning.
            if m.share_memory() && used > f64::from(booked) + 1.0 {
                Checks { attempt, job: &job.id }.memory(&tx, used, booked)?;
            }
            record(&tx, &job.id, "memory", &format!("{} now books {new} GB {why}.", job.id))?;
            tx.commit()?;
            changed = true;
        }
        self.monitor.measured = None;
        if freeze {
            self.freeze(true)
        }
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "resource_tests.rs"]
mod tests;
