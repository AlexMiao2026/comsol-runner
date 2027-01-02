//! RAM bookings follow working sets. Windows job caps divide one system Commit budget.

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
    queue::Job,
    settings::{Commit, Machine, Ram, Usage, Utilization, recent},
};
use rusqlite::{Connection, params};

const GB: u64 = 1024;
fn gb(mb: u64) -> f64 {
    mb as f64 / GB as f64
}

#[derive(Default)]
pub(super) struct Budget {
    commit: Option<u64>,
    starts: std::collections::HashMap<String, u64>,
    available: u64,
    probes: u64,
    pressure: Option<Pressure>,
}

impl Budget {
    pub fn start_cap(&self, id: &str) -> Option<u64> {
        self.starts.get(id).copied()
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
            machine.commit = None;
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
                probes = (u64::from(inputs.probes) * worker::size::MEMORY_MB).max(committed);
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
                // The booking survives a dip in use. Only live bytes are added back to system free.
                if monitor.peak_commit > 0
                    && let Some(demand) = inputs.jobs.get_mut(&job.id)
                {
                    let estimates = demand
                        .by_machine
                        .entry(machine.id.clone())
                        .or_insert_with(|| [demand.cpu.clone(), demand.gpu.clone()]);
                    let estimate = &mut estimates[usize::from(job.gpu)];
                    let booked = estimate.commit_mb(job.memory.unwrap_or(0), None);
                    estimate.commit_gb = gb(booked.max(memory::commit_with_margin(monitor.peak_commit)));
                }
                if let Some(reason) = &monitor.unconfirmed {
                    job.warning = super::events::confirmation(reason, active.stop.is_some() || monitor.pressure_stop);
                } else if let Some(warning) = monitor.commit_warning() {
                    // Leaving the threshold refreshes the row and restores any earlier warning.
                    job.warning = warning;
                }
                job.paused = monitor.frozen_at.is_some();
                if job.paused {
                    job.stage = "Paused to protect memory".into();
                    job.end = None;
                } else if job.stage == "Paused to protect memory" {
                    job.stage.clear();
                }
                if !monitor.fresh() || monitor.sample.is_none() || (monitor.remote && !machine.online) {
                    job.in_use = None;
                    continue;
                }
                if let Some(sample) = &monitor.sample {
                    let memory = gb(sample.memory_mb);
                    job.in_use = Some(sample.in_use());
                    machine.ours.cores += sample.cores;
                    machine.ours.memory += memory;
                    committed += sample.reserved_mb.unwrap_or(0);
                    gpu += monitor.gpu_used.unwrap_or(0);
                }
            }
            let at_ms = if local { computer.measured_at } else { (machine.last_seen * 1000.).round() as i64 };
            let (ram_mb, usage, free, total_commit, gpu_free) = if local {
                machine.gpu_load = computer.gpu_load;
                let commit = worker::commit_mb();
                (
                    f64::from(computer.memory_mb),
                    computer.in_use(),
                    commit.map(|c| c.0),
                    commit.map(|c| c.1),
                    computer.gpu_free_mb,
                )
            } else {
                let total = machine.others;
                machine.others.cores = (total.cores - machine.ours.cores).max(0.);
                machine.others.memory = (total.memory - machine.ours.memory).max(0.);
                let Some(sample) = sample.filter(|_| machine.online) else { continue };
                machine.gpu_load = sample.gpu_load_at(at_ms);
                (f64::from(machine.memory_mb), total, sample.commit_free_mb, sample.commit_total_mb, sample.gpu_free_mb)
            };
            // Use the whole-system sample before splitting off the runner's own worker estimates.
            let cores = if local { computer.cores } else { machine.cores };
            let percent = usage.cores / f64::from(cores) * 100.;
            if (0.0..=100.).contains(&percent) {
                machine.cpu_load = Some(Utilization { at_ms, percent });
            }
            // System free already excludes every live allocation. Add managed usage back
            // once, then charge max(estimated, live) once per job, including probes.
            machine.commit = free.zip(total_commit).filter(|(n, t)| *t > 0 && n <= t).map(|(free_mb, limit_mb)| {
                Commit { at_ms, free_mb, limit_mb, pressure: memory::pressure(gb(free_mb), gb(limit_mb)) }
            });
            let room = machine.commit.map(|c| c.free_mb.saturating_add(committed).saturating_sub(4 * GB));
            let ram_free = ram_mb - usage.memory * GB as f64;
            let pressure = memory::pressure(ram_free, ram_mb);
            let total_mb = if local { computer.memory_mb } else { machine.memory_mb };
            let used_mb = (usage.memory * GB as f64).round() as u32;
            if total_mb > 0 && used_mb <= total_mb {
                machine.ram = Some(Ram { at_ms, used_mb, total_mb, pressure });
            }
            inputs.machines.insert(
                machine.id.clone(),
                Limits {
                    commit_gb: room.map(gb),
                    commit_unavailable: room.is_none()
                        && if local { cfg!(windows) } else { machine.system.starts_with("Windows") },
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
                    pressure: Some(pressure.max(machine.commit.map_or(Pressure::Normal, |c| c.pressure))),
                    starts: Default::default(),
                },
            );
        }
        settings::update_usage(&mut state.machines, computer);
    }

    /// All starts in this dispatch are included, even before the workers send their first sample.
    pub fn caps(&mut self, state: &State, inputs: &Inputs, starts: &[Start]) {
        for (id, budget) in &mut self.budgets {
            let Some(commit) = budget.commit else { continue };
            let available = commit.saturating_sub(budget.probes);
            let mut bookings = Vec::new();
            let mut peaks = Vec::new();
            let mut owners = Vec::new();
            let mut live = Vec::new();
            let need = |job: &str, gpu: bool, memory: u32, used: Option<u64>| {
                inputs.jobs.get(job).map_or_else(
                    || (u64::from(memory) * GB).max(used.unwrap_or(0)),
                    |d| d.estimate(id, gpu).commit_mb(memory, used),
                )
            };
            for (attempt, worker) in &self.active {
                let m = &worker.monitor;
                if &m.machine != id {
                    continue;
                }
                let Some(job) = state.jobs.iter().find(|j| j.id == m.id) else { continue };
                let used = job.in_use.as_ref().and_then(|u| u.commit).map(|n| (n * GB as f64) as u64);
                bookings.push(need(&job.id, job.gpu, job.memory.unwrap_or(0), used));
                peaks.push(m.peak_commit.max(used.unwrap_or(0)));
                live.push(used.unwrap_or(0));
                owners.push((Some(*attempt), &job.id));
            }
            for start in starts.iter().filter(|s| &s.machine == id) {
                let requested = need(&start.id, start.gpu, start.memory, None);
                bookings.push(requested);
                peaks.push(requested);
                live.push(0);
                owners.push((None, &start.id));
            }
            // Give up safety margins before giving up space for a repeat of an observed peak.
            let caps = memory::caps(available, &bookings)
                .or_else(|| memory::caps(available, &peaks))
                .or_else(|| memory::caps(available, &live))
                .unwrap_or(live);
            for ((attempt, job), cap) in owners.into_iter().zip(caps) {
                let cap = cap.max(1);
                let Some(attempt) = attempt else {
                    budget.starts.insert(job.clone(), cap);
                    continue;
                };
                let Some(active) = self.active.get_mut(&attempt) else { continue };
                let m = &mut active.monitor;
                if active.stop.is_some()
                    || m.collecting
                    || m.pressure_stop
                    || !m.fresh()
                    || (m.sample.is_none() && m.cap.is_none())
                {
                    continue;
                }
                if m.cap.is_none_or(|n| n > cap || cap - n >= 16) {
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
        let mut running = self
            .active
            .values()
            .filter(|a| {
                let m = &a.monitor;
                m.machine == machine.id && !m.freeze.unwrap_or(m.frozen_at.is_some())
            })
            .count();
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
                let why = pressure_reason(machine);
                if pressure == Pressure::Stop {
                    let commit = machine
                        .commit
                        .filter(|c| c.pressure == Pressure::Stop)
                        .map(|_| active.monitor.peak_commit.max(1));
                    active.request_stop(db, attempt, &why, &why, commit)?;
                } else if !job.paused && active.monitor.freeze != Some(true) {
                    active.pause(db, &why)?;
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
                    let estimate = demand.estimate(&machine.id, job.gpu);
                    if estimate.seconds.is_some() { estimate.gb.min(booked) } else { 0 }
                })
                .max(demand.minimum);
            let here = available.saturating_sub(total - booked).max(booked);
            let largest =
                state.machines.iter().map(|m| m.memory_limit).max().unwrap_or(machine.memory_limit).max(booked);
            let room = Room { here, largest, floor, starts_here: m.starts };
            let other_running = running > usize::from(!m.freeze.unwrap_or(job.paused));
            let pending = m.freeze;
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
            // Concurrent approaches to a cap must leave one worker making progress.
            if pending != active.monitor.freeze {
                if active.monitor.freeze == Some(true) {
                    running = running.saturating_sub(1);
                } else {
                    running += 1;
                }
            }
        }
        Ok(false)
    }
}

fn pressure_reason(machine: &Machine) -> String {
    let mut reasons = Vec::new();
    let mut check = |name: &str, free: u64, total: u64, pressure| {
        let percent = match pressure {
            Pressure::Stop => 3,
            Pressure::Freeze => 5,
            Pressure::Hold => 10,
            Pressure::Normal => return,
        };
        reasons.push(format!("{name} free {free} MiB below {percent}% of {total} MiB."));
    };
    if let Some(c) = machine.commit {
        check("Commit", c.free_mb, c.limit_mb, c.pressure);
    }
    if let Some(r) = machine.ram {
        check("RAM", u64::from(r.total_mb - r.used_mb), u64::from(r.total_mb), r.pressure);
    }
    reasons.join(" ")
}

impl Active {
    fn pause(&mut self, db: &mut Connection, reason: &str) -> Result<()> {
        let tx = db.transaction()?;
        let id = &self.monitor.id;
        let when = comsolq_shared::words::stamp(crate::shared::seconds(crate::shared::now()));
        record(&tx, id, "warning", &format!("{id} {when} · {reason} Pausing."))?;
        tx.commit()?;
        self.freeze(true);
        Ok(())
    }

    fn freeze(&mut self, on: bool) {
        let m = &mut self.monitor;
        let Some(sample) = &m.sample else { return };
        if m.freeze.unwrap_or(sample.frozen) != on {
            let _ = self.controls.send(Control::Freeze(on));
            m.freeze = Some(on);
        }
    }

    fn end_for_memory(&mut self, db: &mut Connection, attempt: i64, why: &str) -> Result<()> {
        self.request_stop(db, attempt, why, why, None)
    }

    fn request_stop(
        &mut self,
        db: &mut Connection,
        attempt: i64,
        reason: &str,
        message: &str,
        commit: Option<u64>,
    ) -> Result<()> {
        let tx = db.transaction()?;
        if tx.execute(
            "UPDATE run_control SET pressure_stop=? WHERE attempt_id=? AND pressure_stop IS NULL",
            params![reason, attempt],
        )? > 0
        {
            if let Some(mb) = commit {
                tx.execute("UPDATE attempt SET commit_retry_mb=? WHERE id=?", params![i64::try_from(mb)?, attempt])?;
            }
            let when = comsolq_shared::words::stamp(crate::shared::seconds(crate::shared::now()));
            record(&tx, &self.monitor.id, "memory", &format!("{} {when} · {message}", self.monitor.id))?;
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
        let used_mb = sample.memory_mb;
        let used = gb(used_mb);
        let ram_room = f64::from(room.here);
        let near_commit = sample.near_commit_cap();
        if job.paused || m.freeze == Some(true) {
            if job.paused && (!others || (fit && !near_commit && (used < ram_room * 0.9 || used <= f64::from(booked))))
            {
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
            (room.watching(booked, used, ram_room, m.share_memory() && others), "live RAM", used)
        };
        let freeze = matches!(decision, Decision::Freeze(_));
        let new = match decision {
            Decision::TooLarge => {
                let failure = MemoryError::TooLarge {
                    earlier: false,
                    request_mb: None,
                    observed_mb: used_mb.max(m.measured.map_or(0, |(mb, _)| mb)),
                    limit_gb: room.largest,
                };
                self.request_stop(
                    db,
                    attempt,
                    &serde_json::to_string(&failure)?,
                    &failure.message_for(m.python),
                    None,
                )?;
                return Ok(true);
            }
            Decision::Retry { .. } => {
                self.end_for_memory(
                    db,
                    attempt,
                    &format!("RAM {observed:.2} GB from {source} exceeds {} GB available.", room.here),
                )?;
                return Ok(true);
            }
            Decision::Freeze(n) => n.min(room.largest),
            Decision::Book(n) => n,
        };
        let mut changed = false;
        if new != booked {
            let tx = db.transaction()?;
            let why = format!("from {source} ({observed:.2} GB RAM)");
            tx.execute(
                "UPDATE attempt SET memory_mb=?1,memory_from=?2,
              memory_most_mb=CASE WHEN memory_most_mb>=?1 THEN memory_most_mb END WHERE id=?3 AND ended_at IS NULL",
                params![i64::from(new) * 1024, why, attempt],
            )?;
            // Bookings grow in whole GB. A single extra unit needs no warning.
            if m.share_memory() && used > f64::from(booked) + 1.0 {
                Checks { attempt, job: &job.id }.memory(
                    &tx,
                    used_mb,
                    booked,
                    m.sample_ms.unwrap_or_else(crate::shared::now),
                )?;
            }
            record(&tx, &job.id, "memory", &format!("{} now books {new} GB {why}.", job.id))?;
            tx.commit()?;
            changed = true;
        }
        let pause = if freeze {
            Some(format!("RAM {used_mb} MiB reached 90% of {} MiB available.", u64::from(room.here) * GB))
        } else if near_commit && others {
            m.commit_warning()
        } else {
            None
        };
        self.monitor.measured = None;
        if let Some(reason) = pause {
            self.pause(db, &reason)?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "resource_tests.rs"]
mod tests;
