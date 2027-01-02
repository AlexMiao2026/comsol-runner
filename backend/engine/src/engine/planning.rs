//! The actor refreshes these inputs when jobs change. Pulses only use the cached values.

use crate::operations::MemoryError;
use crate::queue;
use crate::shared::{Result, now, seconds};
use comsolq_engine::memory::{self, Match, Peak};
use comsolq_engine::runs::command::replay_home;
pub(super) use comsolq_engine::schedule::plan_checked as plan;
use comsolq_engine::schedule::{Demand, Inputs};
use comsolq_shared::State;
use comsolq_shared::python::{PythonJob, is_script};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Read the proposed queue inside the caller's uncommitted transaction. Never dispatch its starts.
pub(crate) fn preview(
    db: &Connection,
    state: &State,
    live: &Inputs,
    data: &mut Value,
    text: &mut String,
    changed: &[String],
) -> Result<()> {
    let queue = queue::read(db)?;
    let mut copy = State {
        jobs: queue.jobs,
        machines: state.machines.clone(),
        python_environments: state.python_environments.clone(),
        python_version: state.python_version,
        paused: queue.paused,
        now: seconds(now()),
        ..State::default()
    };
    // Only queue choices are speculative. Use the same verified capacity and running reservations as dispatch.
    let mut snapshot = inputs(db)?;
    snapshot.replay_helpers.clone_from(&live.replay_helpers);
    snapshot.machines.clone_from(&live.machines);
    snapshot.mesh_usage.clone_from(&live.mesh_usage);
    for job in copy.jobs.iter_mut().filter(|j| j.is_active()) {
        if let Some(current) = state.jobs.iter().find(|old| old.id == job.id) {
            job.in_use.clone_from(&current.in_use);
            job.paused = current.paused;
        }
        if let (Some(demand), Some(current)) = (snapshot.jobs.get_mut(&job.id), live.jobs.get(&job.id)) {
            demand.cpu.extra_reserved_gb = current.cpu.extra_reserved_gb;
            demand.gpu.extra_reserved_gb = current.gpu.extra_reserved_gb;
        }
    }
    plan(&mut copy, &snapshot);
    let waiting: Vec<_> = copy.jobs.iter().filter(|j| j.is_waiting()).collect();
    let changed: HashSet<_> = changed.iter().collect();
    for j in &waiting {
        if changed.contains(&j.id) {
            text.push_str(&format!("\n{} {}", j.id, j.why));
        }
    }
    data["plan"] = json!(waiting);
    Ok(())
}

pub(super) fn inputs(db: &Connection) -> Result<Inputs> {
    let mut inputs = Inputs { replay: replay_home()?.is_some(), ..Inputs::default() };
    inputs.cutoff_holds = crate::execution::cutoff_holds(db)?;
    inputs.probes = db.query_row("SELECT count(*) FROM live_mesh", [], |r| r.get(0))?;
    let mut requests = db.prepare_cached(
        "WITH live AS (SELECT DISTINCT submission_id,script FROM job WHERE ended_at IS NULL)
         SELECT j.submission_id,j.script,a.gpu,max(coalesce(a.request_ram_mb,a.request_mb)),
                CASE WHEN j.experiment_id IS NOT NULL THEN j.asked_machine END AS target
         FROM live l JOIN job j ON j.submission_id=l.submission_id AND j.script=l.script
         JOIN attempt a ON a.job_id=j.id WHERE a.purpose='solve' AND a.request_mb IS NOT NULL
         GROUP BY j.submission_id,j.script,a.gpu,target",
    )?;
    let mut batch = HashMap::new();
    let mut ask = requests.query([])?;
    while let Some(r) = ask.next()? {
        let group = (r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, Option<String>>(4)?);
        batch.insert(group, r.get::<_, f64>(3)?);
    }
    // A shared estimate is never written back as another model's observed mesh.
    let mut sizes = HashMap::new();
    let mut measured = db.prepare_cached(
        "SELECT j.submission_id,j.script,max(coalesce(j.unknowns,m.unknowns))
         FROM mesh_endpoints e JOIN job j ON j.id=e.id
         LEFT JOIN mesh m ON j.fingerprint=m.fingerprint
         WHERE j.python IS NULL
         GROUP BY j.submission_id,j.script
         HAVING count(coalesce(j.unknowns,m.unknowns))=count(*)",
    )?;
    let mut rows = measured.query([])?;
    while let Some(r) = rows.next()? {
        sizes.insert((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, i64>(2)?);
    }
    let mut history = HashMap::<(String, bool), Vec<Observation>>::new();
    let mut candidates = Vec::new();
    let mut jobs = db.prepare_cached(
        "SELECT j.id, j.kind, coalesce(j.unknowns,m.unknowns), i.min_memory_mb,
                j.state='waiting' AND EXISTS (
                    SELECT 1 FROM job old WHERE old.state IN ('running','stopping')
                    AND (old.id=j.again_of OR (old.fingerprint=j.fingerprint AND old.dedup_scope=j.dedup_scope))
                ),j.submission_id,j.script,j.fingerprint IN (SELECT fingerprint FROM live_mesh),
                s.submitted_at,j.run,EXISTS (
                    SELECT 1 FROM attempt a WHERE a.job_id=j.id AND a.ended_at IS NULL AND a.stage IN ('collect','check')
                ),j.setup,CASE WHEN j.experiment_id IS NOT NULL THEN j.asked_machine END,j.python
         FROM job j JOIN submission s ON j.submission_id=s.id JOIN job_input i ON i.job_id = j.id LEFT JOIN mesh m ON j.fingerprint=m.fingerprint
         WHERE j.ended_at IS NULL AND (j.latest = 1 OR j.state IN ('running', 'stopping'))",
    )?;
    let mut rows = jobs.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let setup = row.get_ref(11)?.as_str()?;
        let submission = row.get(5)?;
        let script = row.get_ref(6)?.as_str()?;
        let python = row.get::<_, Option<String>>(13)?.as_deref().map(serde_json::from_str::<PythonJob>).transpose()?;
        if python.is_some() != is_script(script) {
            return Err(format!("{id} has inconsistent Python settings for {script}.").into());
        }
        let unknowns = if python.is_some() {
            None
        } else {
            row.get::<_, Option<i64>>(2)?.max(sizes.get(&(submission, script.to_owned())).copied())
        };
        // Python and COMSOL share the sweep kind but never share measurements.
        let observations = match history.entry((kind.clone(), python.is_some())) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(observations(db, &kind, python.is_some())?)
            }
        };
        candidates.clear();
        candidates.extend(observations.iter().filter_map(|o| o.matching(setup, submission, script, unknowns)));
        let unknowns = unknowns.map(|n| n as u64);
        let mut demand = Demand {
            cpu: if python.is_some() && candidates.is_empty() {
                memory::Estimate { gb: 1, source: "for the first Python run".into(), ..Default::default() }
            } else {
                memory::estimate(&kind, unknowns, false, &candidates)
            },
            gpu: if python.is_some() {
                Default::default()
            } else {
                memory::estimate(&kind, unknowns, true, &candidates)
            },
            minimum: row.get::<_, Option<u32>>(3)?.unwrap_or_default().div_ceil(1024),
            replacing_active: row.get(4)?,
            measuring: python.is_none() && row.get(7)?,
            python,
            submitted: (row.get(8)?, row.get(5)?, row.get(9)?),
            collecting: row.get(10)?,
            ..Demand::default()
        };
        for (gpu, estimate) in [(false, &mut demand.cpu), (true, &mut demand.gpu)] {
            if let Some(mb) = batch.get(&(row.get(5)?, row.get(6)?, gpu, row.get(12)?)) {
                solver(estimate, *mb);
            }
        }
        retries(db, &id, &mut demand)?;
        inputs.jobs.insert(id, demand);
    }
    Ok(inputs)
}

struct Observation {
    setup: String,
    submission: i64,
    script: String,
    peak: Peak,
}

impl Observation {
    fn matching(&self, setup: &str, submission: i64, script: &str, size: Option<i64>) -> Option<Peak> {
        let same_script = script == self.script;
        let related = if setup == self.setup {
            Match::Setup
        } else if submission == self.submission && same_script {
            Match::Batch
        } else if same_script && size.is_some() && self.peak.unknowns.is_some() {
            Match::Script
        } else {
            let wanted = size? as f64;
            if submission != self.submission && !(wanted / 1.5..=wanted * 1.5).contains(&(self.peak.unknowns? as f64)) {
                return None;
            }
            Match::Study
        };
        Some(Peak { related, ..self.peak.clone() })
    }
}

fn observations(db: &Connection, kind: &str, python: bool) -> Result<Vec<Observation>> {
    let mut query = db.prepare_cached(
        "SELECT j.setup, j.submission_id, j.script, j.unknowns,
                a.gpu, a.peak_memory_mb, coalesce(a.peak_reserved_mb, 0), coalesce(a.peak_gpu_memory_mb, 0),
                (a.ended_at - a.started_at) / 1000.0 - a.frozen_s
         FROM job j JOIN attempt a ON a.job_id = j.id
         WHERE j.state='done' AND j.kind=? AND (j.python IS NOT NULL)=? AND a.purpose='solve' AND a.ended_at IS NOT NULL
            AND a.requeued_why IS NULL AND a.peak_memory_mb > 0 ORDER BY j.id, a.id",
    )?;
    let rows = query.query_map(params![kind, python], |row| {
        Ok(Observation {
            setup: row.get(0)?,
            submission: row.get(1)?,
            script: row.get(2)?,
            peak: Peak {
                related: Match::Study,
                unknowns: row.get::<_, Option<i64>>(3)?.map(|n| n as u64),
                gpu: row.get(4)?,
                gb: row.get::<_, f64>(5)? / 1024.,
                reserved_gb: row.get::<_, f64>(6)? / 1024.,
                gpu_gb: row.get::<_, f64>(7)? / 1024.,
                seconds: row.get(8)?,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn solver(estimate: &mut memory::Estimate, mb: f64) {
    let earlier = estimate.seconds.map(|_| estimate.gb);
    estimate.solver(mb / 1024.);
    if let Some(floor) = earlier {
        estimate.gb = estimate.gb.max(floor);
    }
}

fn retries(db: &Connection, id: &str, demand: &mut Demand) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT a.gpu, max(coalesce(a.request_ram_mb,a.request_mb)),
                count(*) FILTER (WHERE a.job_id=?1 AND a.requeued_why = 'no room'),
                max(a.memory_mb) FILTER (WHERE a.job_id=?1 AND a.requeued_why = 'out of memory'),
                count(*) FILTER (WHERE a.requeued_why = 'GPU memory'),
                max(a.refused_mb) FILTER (WHERE a.job_id=?1),
                max(a.peak_memory_mb) FILTER (WHERE a.job_id=?1 AND a.requeued_why='no room'),
                max(a.request_mb - a.request_ram_mb)
         FROM job j JOIN attempt a ON a.job_id=j.id
         WHERE (j.fingerprint,j.dedup_scope)=(SELECT fingerprint,dedup_scope FROM job WHERE id=?1)
           AND a.purpose = 'solve' GROUP BY a.gpu",
    )?;
    let mut rows = query.query([id])?;
    while let Some(row) = rows.next()? {
        let estimate = if row.get(0)? { &mut demand.gpu } else { &mut demand.cpu };
        if let Some(mb) = row.get::<_, Option<f64>>(1)? {
            solver(estimate, mb);
        }
        if let Some(extra) = row.get::<_, Option<f64>>(7)? {
            estimate.extra_reserved_gb = estimate.extra_reserved_gb.max(extra / 1024.);
        }
        if let Some(peak) = row.get::<_, Option<f64>>(6)?
            && peak / 1024. > f64::from(estimate.needed_gb)
        {
            solver(estimate, peak);
            estimate.source = format!("from the measured peak of {:.1} GB plus 30%", peak / 1024.);
        }
        if let Some(bound) = row.get::<_, Option<f64>>(5)? {
            solver(estimate, bound + 1.);
            estimate.source = format!("after Windows refused an allocation at {:.1} GB", bound / 1024.);
        }
        demand.alone |= row.get::<_, u32>(2)? >= 2;
        if let Some(mb) = row.get::<_, Option<u32>>(3)?
            && let Some(next) = memory::after_out_of_memory(mb.div_ceil(1024), false)
        {
            estimate.needed_gb = estimate.needed_gb.max(next);
            estimate.gb = estimate.gb.max(next);
            estimate.source = "after running out of memory".into();
        }
        demand.gpu_failed |= row.get::<_, u32>(4)? > 0;
    }
    Ok(())
}

/// Only measured requests can end waiting jobs. An estimate above a limit still starts alone.
pub(super) fn oversized(db: &mut Connection, state: &State, inputs: &Inputs) -> Result<bool> {
    use comsolq_shared::queue::Gpu;
    let Some(limit) = state.machines.iter().map(|m| m.memory_limit).max() else { return Ok(false) };
    let mut changed = false;
    for job in state.jobs.iter().filter(|j| j.is_waiting() && !j.paused && j.restart_after.is_none()) {
        let Some(demand) = inputs.jobs.get(&job.id) else { continue };
        let mut need = if job.set.gpu == Some(Gpu::On) { demand.gpu.needed_gb } else { demand.cpu.needed_gb };
        if job.can_use_gpu
            && job.set.gpu.is_none()
            && !demand.gpu_failed
            && state.machines.iter().any(|m| m.gpu.is_some() && m.gpu_allowed)
        {
            need = need.min(demand.gpu.needed_gb);
        }
        if need <= limit {
            continue;
        }
        // A booking for a retry may have grown or an owner may have lowered a limit.
        // Neither case is proof that this model is too large.
        let sample = db
            .query_row(
                "SELECT a.request_mb,coalesce(a.request_ram_mb,a.request_mb) AS observed
             FROM job j JOIN attempt a ON a.job_id=j.id JOIN job target ON target.id=?1
             WHERE ((j.fingerprint=target.fingerprint AND j.dedup_scope=target.dedup_scope)
                 OR (j.submission_id=target.submission_id AND j.script=target.script
                     AND (j.experiment_id IS NULL OR j.asked_machine IS target.asked_machine)))
             AND a.purpose='solve' AND a.request_mb IS NOT NULL
             AND coalesce(a.request_ram_mb,a.request_mb)>?2 AND (target.asked_gpu IS NULL OR target.asked_gpu=a.gpu)
             ORDER BY observed DESC,a.id DESC LIMIT 1",
                params![job.id, i64::from(limit) * 1024],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        let Some((requested, observed)) = sample else { continue };
        let tx = db.transaction()?;
        let failure = MemoryError::TooLarge {
            earlier: true,
            request_mb: Some(u64::try_from(requested.min(observed))?),
            observed_mb: u64::try_from(observed)?,
            limit_gb: limit,
        };
        let msg = failure.message_for(demand.python.is_some());
        tx.execute(
            "UPDATE job SET state='failed',ended_at=?,error_title=?,error_detail=? WHERE id=? AND state='waiting'",
            params![now(), msg, failure.detail(None)?, job.id],
        )?;
        crate::execution::record(&tx, &job.id, "ended", &format!("{} {msg}", job.id))?;
        crate::operations::ended(&tx, &job.id)?;
        tx.commit()?;
        changed = true;
    }
    Ok(changed)
}
