//! Only the actor grants a measurement slot. Its lifetime covers staging, probing and cleanup.
//! Dropping the engine cancels probes and waits for their private process groups to exit.

use super::{Engine, Pool, Submission, planning};
use crate::shared::{Result, history};
use crate::submission::measure::{Probe, Reading};
use comsolq_engine::{
    runs::worker::{Sample, size},
    schedule,
};
use comsolq_shared::{Answer, settings::Machine};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

const MAX_PROBES: u32 = 2;

#[cfg(test)]
#[path = "sizing_tests.rs"]
mod tests;

type Completed<T> = std::result::Result<T, String>;

pub(super) enum Outcome {
    Checked(Submission, Completed<Box<Probe>>),
    Done(String, Completed<Reading>),
}

enum Owner {
    Request(Submission),
    Waiting(String),
}

struct Active {
    owner: Owner,
    control: Arc<size::Control>,
    worker: JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct Sizing {
    active: HashMap<String, Active>,
    candidates: Vec<String>,
    failed: HashSet<String>,
}

impl Drop for Sizing {
    fn drop(&mut self) {
        for active in self.active.values() {
            active.control.cancel();
        }
        for (_, active) in self.active.drain() {
            let _ = active.worker.join();
        }
    }
}

impl Sizing {
    pub(super) fn reload(&mut self, db: &Connection) -> Result<()> {
        let mut query = db.prepare_cached(
            "SELECT j.id FROM mesh_endpoints e JOIN job j ON j.id=e.id
         JOIN job_input i ON i.job_id=j.id
         JOIN submission_source s ON s.submission_id=j.submission_id
         WHERE j.latest=1 AND j.state='waiting' AND j.paused_by IS NULL
           AND j.python IS NULL AND j.kind<>'images' AND j.unknowns IS NULL
           AND NOT EXISTS(SELECT 1 FROM mesh WHERE fingerprint=j.fingerprint)
           AND NOT EXISTS(SELECT 1 FROM job same WHERE same.fingerprint=j.fingerprint
                         AND same.state IN ('running','stopping','done'))
           AND NOT EXISTS(SELECT 1 FROM job other JOIN attempt a ON a.job_id=other.id
               WHERE other.submission_id=j.submission_id AND other.script=j.script
               AND a.purpose='solve' AND (a.first_solve_mb IS NOT NULL OR other.state='done' OR other.id=j.id))
         ORDER BY j.priority,j.place",
        )?;
        self.candidates = query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        self.failed.retain(|id| self.candidates.contains(id));
        Ok(())
    }

    pub(super) fn sample(&self) -> Sample {
        let mut total = Sample::default();
        for active in self.active.values() {
            let sample = active.control.usage();
            total.cores += sample.cores;
            total.memory_mb += sample.memory_mb;
            if let Some(mb) = sample.reserved_mb {
                *total.reserved_mb.get_or_insert(0) += mb;
            }
        }
        total
    }
}

impl Engine {
    pub(super) fn plan_with_sizing(&mut self) {
        let count = self.inputs.probes;
        if count > 0 {
            // Find out whether a solve could start if the background measurements yielded.
            self.inputs.probes = 0;
            let local_index = self.state.machines.iter().position(|m| m.address.is_none());
            let live = local_index.map(|i| {
                let ours = &mut self.state.machines[i].ours;
                let before = *ours;
                ours.cores = (ours.cores - self.inputs.mesh_usage.cores).max(0.);
                ours.memory = (ours.memory - self.inputs.mesh_usage.memory_mb as f64 / 1024.).max(0.);
                (i, before)
            });
            let ready = planning::plan(&mut self.state, &self.inputs);
            if let Some((index, usage)) = live {
                self.state.machines[index].ours = usage;
            }
            self.inputs.probes = count;
            let local = self.state.machines.iter().find(|m| m.address.is_none());
            let fits = schedule::probe_fits(&self.state, &self.inputs, count);
            for active in self.sizing.active.values() {
                let yield_slot = match &active.owner {
                    Owner::Waiting(id) => {
                        !ready.is_empty()
                            || !self.sizing.candidates.contains(id)
                            || self.state.jobs.iter().find(|j| j.id == *id).is_none_or(|j| {
                                j.set.machine.as_ref().is_some_and(|target| Some(target) != local.map(|m| &m.id))
                            })
                    }
                    Owner::Request(_) => false,
                };
                if !fits || yield_slot {
                    active.control.cancel();
                }
            }
        }
        self.decisions = planning::plan(&mut self.state, &self.inputs);
        for job in
            self.state.jobs.iter_mut().filter(|j| {
                self.sizing.failed.contains(&j.id) && j.is_waiting() && !j.paused && j.restart_after.is_none()
            })
        {
            job.why.push_str(" Mesh size unavailable. Using the current booking.");
        }
    }

    pub(super) fn measure_file(
        &self,
        pool: &Pool,
        request: Submission,
        machine: Machine,
        intake: crate::gateway::Intake,
    ) -> Result<()> {
        let send = pool.sized();
        pool.schedule(move || {
            let result =
                Probe::check_from(&request.request, &machine, &intake).map(Box::new).map_err(|e| e.to_string());
            send(Outcome::Checked(request, result));
        })
    }

    pub(super) fn sized(&mut self, outcome: Outcome, pool: &Pool) -> Result<()> {
        match outcome {
            Outcome::Checked(request, result) => {
                let answer = request.answer.clone();
                if let Err(e) = self.admit(pool, request, result) {
                    let _ = answer.send(Answer::refused(e.to_string()));
                }
            }
            Outcome::Done(key, result) => {
                let Some(active) = self.sizing.active.remove(&key) else { return Ok(()) };
                let _ = active.worker.join();
                self.changed.jobs = true;
                self.db.execute("DELETE FROM live_mesh WHERE fingerprint=?", [&key])?;
                match active.owner {
                    Owner::Request(request) => {
                        let response = (|| -> Result<Answer> {
                            let reading = result?;
                            let by = history::By { who: &request.who, command: request.command.as_deref() };
                            let tx = self.db.transaction()?;
                            reading.save(&tx, &key, by, None)?;
                            tx.commit()?;
                            Ok(Answer::Report(Box::new(reading.report)))
                        })();
                        let _ = request.answer.send(response.unwrap_or_else(|e| Answer::refused(e.to_string())));
                    }
                    Owner::Waiting(id) if !active.control.cancelled() => {
                        let tx = self.db.transaction()?;
                        match result {
                            Ok(reading) => {
                                reading.save(&tx, &key, history::By { who: "engine", command: None }, Some(&id))?
                            }
                            Err(error) => {
                                self.sizing.failed.insert(id.clone());
                                crate::execution::record(
                                    &tx,
                                    &id,
                                    "measured",
                                    &format!("{id} Mesh size unavailable. {error}"),
                                )?;
                            }
                        }
                        tx.commit()?;
                    }
                    Owner::Waiting(_) => (),
                }
            }
        }
        Ok(())
    }

    fn admit(&mut self, pool: &Pool, request: Submission, result: Completed<Box<Probe>>) -> Result<()> {
        let probe = *result?;
        if let Some(report) = probe.cached(&self.db, request.request.context.dry_run)? {
            let _ = request.answer.send(Answer::Report(Box::new(report)));
            return Ok(());
        }
        self.refresh()?;
        let machine = self.state.machines.iter().find(|m| m.address.is_none()).ok_or("No local computer.")?;
        let closed = machine.closed(self.state.now);
        if !closed.is_empty() {
            return Err(format!("Cannot measure on {}. {closed}.", machine.name).into());
        }
        if self.state.paused {
            return Err("The queue is paused.".into());
        }
        if self.sizing.active.contains_key(&probe.fingerprint) {
            return Err("These inputs are already being measured.".into());
        }
        if !self.room_for_probe() {
            return Err("Measuring a mesh needs 2 free cores and 4 GB. Try again when there is room.".into());
        }
        self.start_probe(pool, probe, Owner::Request(request))
    }

    fn room_for_probe(&self) -> bool {
        self.decisions.is_empty()
            && self.inputs.probes < MAX_PROBES
            && schedule::probe_fits(&self.state, &self.inputs, self.inputs.probes + 1)
    }

    pub(super) fn measure_waiting(&mut self, pool: &Pool) -> Result<()> {
        while !self.sizing.candidates.is_empty() && self.room_for_probe() {
            if self.sizing.active.values().any(|a| a.control.cancelled()) {
                break;
            }
            let local = self.state.machines.iter().find(|m| m.address.is_none()).ok_or("No local computer.")?;
            let Some(id) = self
                .sizing
                .candidates
                .iter()
                .find(|id| {
                    !self.sizing.failed.contains(*id)
                        && self.inputs.jobs.get(*id).is_some_and(|d| !d.measuring && !d.replacing_active)
                        && self.state.jobs.iter().any(|j| {
                            j.id == **id
                                && j.restart_after.is_none()
                                && j.set.machine.as_ref().is_none_or(|m| m == &local.id)
                        })
                })
                .cloned()
            else {
                break;
            };
            let probe = Probe::waiting(&self.db, &id)?;
            self.start_probe(pool, probe, Owner::Waiting(id))?;
            self.refresh()?;
        }
        Ok(())
    }

    fn start_probe(&mut self, pool: &Pool, probe: Probe, owner: Owner) -> Result<()> {
        let comsol =
            self.state.machines.iter().find(|m| m.address.is_none()).ok_or("No local computer.")?.comsol.clone();
        let key = probe.fingerprint.clone();
        let fingerprint = key.clone();
        let control = Arc::new(size::Control::default());
        let cancel = Arc::clone(&control);
        let send = pool.sized();
        self.db.execute("INSERT INTO live_mesh(fingerprint) VALUES (?)", [&key])?;
        self.changed.jobs = true;
        let worker = thread::Builder::new().name("mesh".into()).spawn(move || {
            let run = || probe.run(&comsol, &cancel).map_err(|e| e.to_string());
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or_else(|_| Err("The measurement worker stopped unexpectedly.".into()));
            send(Outcome::Done(fingerprint, result));
        });
        match worker {
            Ok(worker) => {
                self.sizing.active.insert(key, Active { owner, control, worker });
            }
            Err(e) => {
                self.db.execute("DELETE FROM live_mesh WHERE fingerprint=?", [&key])?;
                return Err(e.into());
            }
        }
        Ok(())
    }
}

#[test]
fn python_loads_its_booking_and_history_without_a_mesh_probe() -> Result<()> {
    let db = crate::shared::example::database();
    db.execute_batch(
        r#"INSERT INTO submission_source VALUES (2, 'snap-clip');
           INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.3','sample.py',0,'[]');
           UPDATE job SET kind='sweep',gpu_able=0 WHERE submission_id=2;
           UPDATE job SET script='sample.py',python='{"environment":"science"}' WHERE id='J2.3';
           UPDATE job SET setup='s4' WHERE id='J2.1';
           UPDATE attempt SET peak_memory_mb=8192, frozen_s=5 WHERE id=2;"#,
    )?;
    let mut sizing = Sizing::default();
    sizing.reload(&db)?;
    assert!(sizing.candidates.is_empty());
    let inputs = planning::inputs(&db)?;
    let demand = &inputs.jobs["J2.3"];
    assert_eq!(demand.python.as_ref().unwrap().environment, "science");
    assert_eq!((demand.cpu.gb, demand.cpu.seconds), (1, None));
    db.execute("UPDATE job SET script='sample.py',python='{}' WHERE id='J2.1'", [])?;
    assert_eq!(planning::inputs(&db)?.jobs["J2.3"].estimate("win", false).gb, 1);
    db.execute_batch(
        "UPDATE job SET python=(SELECT python FROM job WHERE id='J2.3') WHERE id='J2.1';
                      UPDATE attempt SET exit_code=0,cpu_seconds=42 WHERE id=2",
    )?;
    let inputs = planning::inputs(&db)?;
    let estimate = inputs.jobs["J2.3"].estimate("win", false);
    assert_eq!((estimate.gb, estimate.seconds), (16, Some(50.)));
    db.execute_batch("UPDATE job SET latest=0,fingerprint='f4' WHERE id='J2.1'")?;
    let inputs = planning::inputs(&db)?;
    assert_eq!(inputs.jobs["J2.3"].estimate("win", false).gb, 11);
    Ok(())
}
