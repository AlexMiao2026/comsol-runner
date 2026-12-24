//! The actor refreshes these inputs when jobs change. Pulses only use the cached values.

use crate::operations::MemoryError;
use crate::queue;
use crate::shared::{Result, now, seconds};
use comsolq_engine::memory::{self, Match, Peak};
use comsolq_engine::runs::command::replay_home;
use comsolq_engine::schedule::{self, Decisions, Demand, Inputs};
use comsolq_shared::State;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashSet;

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
         SELECT j.submission_id,j.script,a.gpu,max(coalesce(a.request_ram_mb,a.request_mb))
         FROM live l JOIN job j ON j.submission_id=l.submission_id AND j.script=l.script
         JOIN attempt a ON a.job_id=j.id WHERE a.purpose='solve' AND a.request_mb IS NOT NULL
         GROUP BY j.submission_id,j.script,a.gpu",
    )?;
    let mut batch = std::collections::HashMap::new();
    let mut ask = requests.query([])?;
    while let Some(r) = ask.next()? {
        batch.insert((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?), r.get::<_, f64>(3)?);
    }
    // A shared estimate is never written back as another model's observed mesh.
    let mut sizes = std::collections::HashMap::new();
    let mut measured = db.prepare_cached(
        "SELECT j.submission_id,j.script,max(coalesce(j.unknowns,m.unknowns))
         FROM mesh_endpoints e JOIN job j ON j.id=e.id
         LEFT JOIN mesh m ON j.fingerprint=m.fingerprint
         GROUP BY j.submission_id,j.script
         HAVING count(coalesce(j.unknowns,m.unknowns))=count(*)",
    )?;
    let mut rows = measured.query([])?;
    while let Some(r) = rows.next()? {
        sizes.insert((r.get::<_, i64>(0)?, r.get::<_, String>(1)?), r.get::<_, i64>(2)?);
    }
    let mut jobs = db.prepare_cached(
        "SELECT j.id, j.kind, coalesce(j.unknowns,m.unknowns), i.min_memory_mb,
                j.state='waiting' AND j.fingerprint IN (
                    SELECT fingerprint FROM job WHERE ended_at IS NULL AND state IN ('running','stopping')
                ),j.submission_id,j.script,j.fingerprint IN (SELECT fingerprint FROM live_mesh),
                s.submitted_at,j.run,EXISTS (
                    SELECT 1 FROM attempt a WHERE a.job_id=j.id AND a.ended_at IS NULL AND a.stage IN ('collect','check')
                )
         FROM job j JOIN submission s ON j.submission_id=s.id JOIN job_input i ON i.job_id = j.id LEFT JOIN mesh m ON j.fingerprint=m.fingerprint
         WHERE j.ended_at IS NULL AND (j.latest = 1 OR j.state IN ('running', 'stopping'))",
    )?;
    let mut rows = jobs.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let unknowns = row.get::<_, Option<i64>>(2)?.max(sizes.get(&(row.get(5)?, row.get(6)?)).copied());
        let history = peaks(db, &id, unknowns)?;
        let unknowns = unknowns.map(|n| n as u64);
        let mut demand = Demand {
            cpu: memory::estimate(&kind, unknowns, false, &history),
            gpu: memory::estimate(&kind, unknowns, true, &history),
            minimum: row.get::<_, Option<u32>>(3)?.unwrap_or_default().div_ceil(1024),
            replacing_active: row.get(4)?,
            measuring: row.get(7)?,
            submitted: (row.get(8)?, row.get(5)?, row.get(9)?),
            collecting: row.get(10)?,
            ..Demand::default()
        };
        for (gpu, estimate) in [(false, &mut demand.cpu), (true, &mut demand.gpu)] {
            if let Some(mb) = batch.get(&(row.get(5)?, row.get(6)?, gpu)) {
                solver(estimate, *mb);
            }
        }
        retries(db, &id, &mut demand)?;
        inputs.jobs.insert(id, demand);
    }
    Ok(inputs)
}

/// Each branch can use its own index. An exact match counts just once.
fn peaks(db: &Connection, id: &str, unknowns: Option<i64>) -> Result<Vec<Peak>> {
    let mut query = db.prepare_cached(
        "WITH source AS (SELECT setup, submission_id, script, kind FROM job WHERE id = ?1),
         candidates AS (
           SELECT id FROM job WHERE state = 'done' AND setup = (SELECT setup FROM source)
           UNION SELECT id FROM job WHERE state = 'done' AND submission_id = (SELECT submission_id FROM source)
           UNION SELECT id FROM job WHERE state = 'done' AND ?2 IS NOT NULL AND unknowns IS NOT NULL
                 AND script = (SELECT script FROM source) AND kind = (SELECT kind FROM source)
           UNION SELECT id FROM job WHERE state = 'done' AND unknowns BETWEEN ?2 / 1.5 AND ?2 * 1.5
         )
         SELECT j.setup = s.setup, j.submission_id = s.submission_id, j.script = s.script, j.unknowns,
                a.gpu, a.peak_memory_mb, coalesce(a.peak_reserved_mb, 0), coalesce(a.peak_gpu_memory_mb, 0),
                (a.ended_at - a.started_at) / 1000.0 - a.frozen_s
         FROM candidates c JOIN job j ON j.id = c.id JOIN source s ON j.kind = s.kind
         JOIN attempt a ON a.job_id = j.id
         WHERE a.purpose = 'solve' AND a.ended_at IS NOT NULL AND a.requeued_why IS NULL AND a.peak_memory_mb > 0",
    )?;
    let rows = query.query_map(params![id, unknowns], |row| {
        let related = if row.get(0)? {
            Match::Setup
        } else if row.get::<_, bool>(1)? && row.get::<_, bool>(2)? {
            Match::Batch
        } else if row.get(2)? {
            Match::Script
        } else {
            Match::Study
        };
        Ok(Peak {
            related,
            unknowns: row.get::<_, Option<i64>>(3)?.map(|n| n as u64),
            gpu: row.get(4)?,
            gb: row.get::<_, f64>(5)? / 1024.,
            reserved_gb: row.get::<_, f64>(6)? / 1024.,
            gpu_gb: row.get::<_, f64>(7)? / 1024.,
            seconds: row.get(8)?,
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
         WHERE j.fingerprint=(SELECT fingerprint FROM job WHERE id=?1)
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
        let sample = db.query_row(
            "SELECT a.request_mb,coalesce(a.request_ram_mb,a.request_mb) AS observed
             FROM job j JOIN attempt a ON a.job_id=j.id JOIN job target ON target.id=?1
             WHERE (j.fingerprint=target.fingerprint OR (j.submission_id=target.submission_id AND j.script=target.script))
             AND a.purpose='solve' AND a.request_mb IS NOT NULL
             AND coalesce(a.request_ram_mb,a.request_mb)>?2 AND (target.asked_gpu IS NULL OR target.asked_gpu=a.gpu)
             ORDER BY observed DESC,a.id DESC LIMIT 1",
            params![job.id, i64::from(limit) * 1024], |r| Ok((r.get::<_, i64>(0)?,r.get::<_, i64>(1)?))).optional()?;
        let Some((requested, observed)) = sample else { continue };
        let tx = db.transaction()?;
        let failure = MemoryError::TooLarge {
            earlier: true,
            request_mb: Some(u64::try_from(requested.min(observed))?),
            observed_mb: u64::try_from(observed)?,
            limit_gb: limit,
        };
        let msg = failure.message();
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

/// Old and example jobs have no checked inputs. Keep them visible without reserving a slot.
pub(super) fn plan(state: &mut State, inputs: &Inputs) -> Decisions {
    if inputs.jobs.is_empty() {
        return Decisions::default();
    }
    if state.jobs.iter().all(|job| job.is_ended() || inputs.jobs.contains_key(&job.id)) {
        return schedule::plan_with(state, inputs);
    }
    let mut checked = State {
        now: state.now,
        paused: state.paused,
        machines: state.machines.clone(),
        jobs: state.jobs.iter().filter(|job| inputs.jobs.contains_key(&job.id)).cloned().collect(),
        ..State::default()
    };
    let decisions = schedule::plan_with(&mut checked, inputs);
    let planned = state.jobs.iter_mut().filter(|job| inputs.jobs.contains_key(&job.id));
    for (job, updated) in planned.zip(checked.jobs) {
        *job = updated;
    }
    decisions
}
