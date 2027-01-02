//! A RAM booking controls admission. Only simultaneous system and job overruns can stop a solve.
use super::{Active, Workers, record};
use crate::{
    operations::MemoryError,
    settings::{self, Computer},
    shared::Result,
};
use comsolq_engine::{
    memory,
    runs::worker::Control,
    schedule::{Inputs, Limits},
};
use comsolq_shared::{
    State,
    settings::{Commit, Machine, Pressure, Ram, Usage, Utilization, recent},
};
use rusqlite::{Connection, params};

const GB: u64 = 1024;
fn gb(mb: u64) -> f64 {
    mb as f64 / GB as f64
}

impl Workers {
    pub fn busy(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn account(&mut self, state: &mut State, inputs: &mut Inputs, computer: &Computer) {
        self.gpu_now = computer.gpu_used_mb;
        inputs.machines.clear();
        inputs.replay_helpers.clear();
        for machine in &mut state.machines {
            machine.ram = None;
            machine.commit = None;
            machine.cpu_load = None;
            machine.gpu_load = None;
            let local = machine.address.is_none();
            machine.probe_memory =
                (local && inputs.probes > 0).then(|| comsolq_engine::schedule::probe_booking(inputs.probes));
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
            machine.ours = Usage::default();
            if local {
                machine.ours = Usage { cores: inputs.mesh_usage.cores, memory: gb(inputs.mesh_usage.memory_mb) };
                committed = inputs.mesh_usage.reserved_mb.unwrap_or(0);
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
                } else if job.warning.is_empty()
                    && let Some(warning) = monitor.commit_warning()
                {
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
            let (total_mb, usage, free, total_commit, gpu_free) = if local {
                machine.gpu_load = computer.gpu_load;
                let commit = computer.commit_mb;
                (computer.memory_mb, computer.in_use(), commit.map(|c| c.0), commit.map(|c| c.1), computer.gpu_free_mb)
            } else {
                let total = machine.others;
                machine.others.cores = (total.cores - machine.ours.cores).max(0.);
                machine.others.memory = (total.memory - machine.ours.memory).max(0.);
                let Some(sample) = sample.filter(|_| machine.online) else { continue };
                machine.gpu_load = sample.gpu_load_at(at_ms);
                (machine.memory_mb, total, sample.commit_free_mb, sample.commit_total_mb, sample.gpu_free_mb)
            };
            // Use the whole-system sample before splitting off the runner's own worker estimates.
            let cores = if local { computer.cores } else { machine.cores };
            let percent = usage.cores / f64::from(cores) * 100.;
            if (0.0..=100.).contains(&percent) {
                machine.cpu_load = Some(Utilization { at_ms, percent });
            }
            // System free already excludes every live allocation. Add managed usage back
            // once. The scheduler charges each active job against this room.
            machine.commit = free.zip(total_commit).filter(|(n, t)| *t > 0 && n <= t).map(|(free_mb, limit_mb)| {
                Commit { at_ms, free_mb, limit_mb, pressure: memory::pressure(gb(free_mb), gb(limit_mb)) }
            });
            let room = machine.commit.map(|c| c.free_mb.saturating_add(committed).saturating_sub(4 * GB));
            let used_mb = (usage.memory * GB as f64).floor() as u32;
            if total_mb > 0 && used_mb <= total_mb {
                let pressure = machine.thresholds.pressure(used_mb.into(), total_mb.into());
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
        }
        settings::update_usage(&mut state.machines, computer);
    }

    pub fn protect(&mut self, db: &mut Connection, state: &State) -> Result<bool> {
        let mut changed = false;
        for machine in state.machines.iter().filter(|m| m.online) {
            changed |= self.protect_machine(db, state, machine)?;
        }
        Ok(changed)
    }

    fn protect_machine(&mut self, db: &mut Connection, state: &State, machine: &Machine) -> Result<bool> {
        let Some(ram) = machine.live_ram(state.now).filter(|r| r.total_mb > 0 && r.used_mb <= r.total_mb) else {
            return Ok(false);
        };
        let level = machine.thresholds.pressure(ram.used_mb.into(), ram.total_mb.into());
        if self.active.values().any(|a| a.monitor.machine == machine.id && a.monitor.pressure_stop) {
            return Ok(false);
        }
        // Check the latest working set, never Commit, a peak, or the sum of other jobs.
        let eligible = self.active.iter().filter_map(|(&attempt, active)| {
            let m = &active.monitor;
            if !matches!(level, Pressure::Freeze | Pressure::Stop)
                || m.machine != machine.id
                || m.sample_ms.is_none()
                || !m.fresh()
                || active.stop.is_some()
                || m.collecting
                || m.unconfirmed.is_some()
            {
                return None;
            }
            let used = m.sample.as_ref()?.memory_mb;
            if !m.over_budget(used) {
                return None;
            }
            let job =
                state.jobs.iter().find(|j| j.id == m.id && j.is_active() && j.machine.as_ref() == Some(&machine.id))?;
            Some((attempt, job, used))
        });
        let target = eligible.max_by(|a, b| {
            a.1.priority
                .cmp(&b.1.priority)
                .then_with(|| a.1.start.unwrap_or_default().total_cmp(&b.1.start.unwrap_or_default()))
                .then_with(|| a.0.cmp(&b.0))
        });
        for (&attempt, active) in &mut self.active {
            let m = &mut active.monitor;
            if m.machine != machine.id || !m.fresh() || active.stop.is_some() || m.unconfirmed.is_some() {
                continue;
            }
            let Some(sample) = &m.sample else { continue };
            let selected = target.is_some_and(|t| t.0 == attempt);
            if selected && level == Pressure::Stop {
                continue;
            }
            let freeze = selected && level == Pressure::Freeze;
            if m.freeze.unwrap_or(sample.frozen) != freeze && active.controls.send(Control::Freeze(freeze)).is_ok() {
                m.freeze = Some(freeze);
            }
        }
        let Some((attempt, job, used)) = target.filter(|_| level == Pressure::Stop) else { return Ok(false) };
        let active = self.active.get_mut(&attempt).unwrap();
        let reason = format!(
            "System RAM {} of {} MiB exceeded {}%. Job RAM {used} MiB exceeded its {} MiB budget on attempt {} here.",
            ram.used_mb,
            ram.total_mb,
            machine.thresholds.memory_stop_percent,
            active.monitor.budget_mb,
            active.monitor.starts,
        );
        // Preserve the measured failure for wait/show when no eligible booking could cover a retry.
        let largest = state.machines.iter().map(|m| m.memory_limit).max().unwrap_or(machine.memory_limit);
        let failure = (used > u64::from(largest) * GB).then_some(MemoryError::TooLarge {
            earlier: false,
            request_mb: None,
            observed_mb: used,
            limit_gb: largest,
        });
        active.request_stop(db, attempt, &job.id, &reason, failure)
    }
}

impl Active {
    fn request_stop(
        &mut self,
        db: &mut Connection,
        attempt: i64,
        id: &str,
        reason: &str,
        failure: Option<MemoryError>,
    ) -> Result<bool> {
        let tx = db.transaction()?;
        let decision = failure.map(|error| serde_json::to_string(&error)).transpose()?;
        let detail = failure.map(|error| format!(" {}", error.message_for(self.monitor.python))).unwrap_or_default();
        if tx.execute(
            "UPDATE run_control SET pressure_stop=? WHERE attempt_id=? AND pressure_stop IS NULL",
            params![decision.as_deref().unwrap_or(reason), attempt],
        )? == 0
        {
            return Ok(false);
        }
        record(&tx, id, "memory", &format!("{id} {reason} Stopping this attempt.{detail}"))?;
        tx.commit()?;
        self.monitor.pressure_stop = true;
        let _ = self.controls.send(Control::Kill);
        Ok(true)
    }
}

#[cfg(test)]
#[path = "resource_tests.rs"]
mod tests;
