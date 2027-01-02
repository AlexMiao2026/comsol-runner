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
use rusqlite::{Connection, params};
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
    let mut originals = None;
    let mut candidates = HashMap::<String, Vec<Peak>>::new();
    let mut jobs = db.prepare_cached(
        "SELECT j.id, j.kind, coalesce(j.unknowns,m.unknowns), i.min_memory_mb,
                j.state='waiting' AND EXISTS (
                    SELECT 1 FROM job old WHERE old.state IN ('running','stopping')
                    AND (old.id=j.again_of OR (old.fingerprint=j.fingerprint AND old.dedup_scope=j.dedup_scope))
                ),j.submission_id,j.script,j.fingerprint IN (SELECT fingerprint FROM live_mesh),
                s.submitted_at,j.run,EXISTS (
                    SELECT 1 FROM attempt a WHERE a.job_id=j.id AND a.ended_at IS NULL AND a.stage IN ('collect','check')
                ),j.fingerprint,j.study,j.python,j.asked_cores,e.project_id,e.round,e.task,e.task_key
         FROM job j JOIN submission s ON j.submission_id=s.id JOIN job_input i ON i.job_id = j.id LEFT JOIN mesh m ON j.fingerprint=m.fingerprint
         LEFT JOIN experiment e ON e.id=j.experiment_id
         WHERE j.ended_at IS NULL AND (j.latest = 1 OR j.state IN ('running', 'stopping'))",
    )?;
    let mut rows = jobs.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let kind: String = row.get(1)?;
        let fingerprint = row.get_ref(11)?.as_str()?;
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
        let study: Option<String> = row.get(12)?;
        let settings: Option<String> = row.get(13)?;
        let cores: Option<u32> = row.get(14)?;
        let workload = Workload::read(row)?;
        if python.is_some() && workload.is_some() && originals.is_none() {
            originals = Some(python_originals(db)?);
        }
        let same_inputs = |other: i64| {
            originals
                .as_ref()
                .is_some_and(|files| files.get(&submission).is_some_and(|key| files.get(&other) == Some(key)))
        };
        for old in observations.iter() {
            if old.workload != workload
                || old.script != script
                || old.study != study
                || old.settings != settings
                || cores.is_some_and(|n| n != old.cores)
            {
                continue;
            }
            // The fingerprint covers all staged inputs, parameters and runtime settings.
            // A batch shares its immutable files. Use its maximum as a conservative fallback
            // for new parameter values, never as an exact repeat.
            let related = if old.fingerprint == fingerprint {
                Match::Setup
            } else if python.is_some()
                && (old.submission == submission || (workload.is_some() && same_inputs(old.submission)))
            {
                Match::PythonTrial
            } else if old.submission == submission {
                Match::Batch
            } else {
                continue;
            };
            candidates.entry(old.machine.clone()).or_default().push(Peak { related, ..old.peak.clone() });
        }
        let unknowns = unknowns.map(|n| n as u64);
        let cold = if python.is_some() {
            memory::Estimate { gb: 1, source: "for the first Python run".into(), ..Default::default() }
        } else {
            memory::estimate(&kind, unknowns, false, &[])
        };
        let mut demand = Demand {
            gpu: if python.is_some() { Default::default() } else { cold.clone() },
            cpu: cold,
            minimum: row.get::<_, Option<u32>>(3)?.unwrap_or_default().div_ceil(1024),
            replacing_active: row.get(4)?,
            measuring: python.is_none() && row.get(7)?,
            python,
            submitted: (row.get(8)?, row.get(5)?, row.get(9)?),
            collecting: row.get(10)?,
            ..Demand::default()
        };
        for (machine, peaks) in &candidates {
            let cpu = memory::estimate(&kind, unknowns, false, peaks);
            let gpu = memory::estimate(&kind, unknowns, true, peaks);
            demand.by_machine.insert(machine.clone(), [cpu, gpu]);
        }
        retries(db, &id, &mut demand)?;
        inputs.jobs.insert(id, demand);
    }
    Ok(inputs)
}

/// Compare the entire staged file set once per queue refresh. Missing hashes cannot match.
fn python_originals(db: &Connection) -> Result<HashMap<i64, String>> {
    let mut query = db.prepare_cached(
        "SELECT submission_id,json_group_array(json_array(path,sha256) ORDER BY path)
         FROM file WHERE category='original' AND submission_id IN
             (SELECT submission_id FROM job WHERE python IS NOT NULL AND experiment_id IS NOT NULL)
         GROUP BY submission_id HAVING min(length(coalesce(sha256,'')))=64",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A single input script can dispatch unrelated experimental tasks. Keys survive renumbering.
#[derive(PartialEq)]
enum Workload {
    Key(i64, String),
    Number(i64, i64, i64),
}

impl Workload {
    fn read(row: &rusqlite::Row) -> rusqlite::Result<Option<Self>> {
        let Some(project) = row.get::<_, Option<i64>>("project_id")? else { return Ok(None) };
        Ok(Some(match row.get("task_key")? {
            Some(key) => Self::Key(project, key),
            None => Self::Number(project, row.get("round")?, row.get("task")?),
        }))
    }
}

struct Observation {
    workload: Option<Workload>,
    fingerprint: String,
    submission: i64,
    script: String,
    machine: String,
    study: Option<String>,
    settings: Option<String>,
    cores: u32,
    peak: Peak,
}

fn observations(db: &Connection, kind: &str, python: bool) -> Result<Vec<Observation>> {
    let mut query = db.prepare_cached(
        "SELECT j.fingerprint, j.submission_id, j.script, j.unknowns,
                a.gpu, a.peak_memory_mb, coalesce(a.peak_reserved_mb, 0), coalesce(a.peak_gpu_memory_mb, 0),
                (a.ended_at - a.started_at) / 1000.0 - a.frozen_s, a.machine_id, j.study, j.python, a.cores,
                e.project_id,e.round,e.task,e.task_key
         FROM job j JOIN completed_peaks a ON a.job_id = j.id LEFT JOIN experiment e ON e.id=j.experiment_id
         WHERE j.kind=? AND (j.python IS NOT NULL)=? ORDER BY j.id, a.id",
    )?;
    let rows = query.query_map(params![kind, python], |row| {
        Ok(Observation {
            workload: Workload::read(row)?,
            fingerprint: row.get(0)?,
            machine: row.get(9)?,
            study: row.get(10)?,
            settings: row.get(11)?,
            cores: row.get(12)?,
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

fn retries(db: &Connection, id: &str, demand: &mut Demand) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT gpu, machine_id, requeued_why, memory_mb, peak_memory_mb, commit_retry_mb, refused_mb, retry_error IS NOT NULL
         FROM attempt WHERE job_id=? AND purpose='solve' AND requeued_why IS NOT NULL ORDER BY number",
    )?;
    let mut rows = query.query([id])?;
    while let Some(row) = rows.next()? {
        let gpu = row.get::<_, bool>(0)?;
        let index = usize::from(gpu);
        let machine: String = row.get(1)?;
        let reason: String = row.get(2)?;
        if row.get::<_, bool>(7)? {
            demand.last_failure = Some(machine.clone());
        }
        if reason == "GPU memory" {
            demand.gpu_failed = true;
            continue;
        }
        if let Some(mb) = row.get::<_, Option<f64>>(5)?.or(row.get::<_, Option<f64>>(6)?) {
            let pair = demand.by_machine.entry(machine).or_insert_with(|| [demand.cpu.clone(), demand.gpu.clone()]);
            let estimate = &mut pair[index];
            // An allocation retry already includes headroom. A refused limit must be exceeded.
            let required = if reason == "out of memory" { mb } else { mb + 1. };
            estimate.retry_commit_gb = estimate.retry_commit_gb.max(required / 1024.);
            estimate.commit_gb = estimate.commit_gb.max(estimate.retry_commit_gb);
            continue;
        }
        let fallback = if gpu { &mut demand.gpu } else { &mut demand.cpu };
        for estimate in std::iter::once(fallback).chain(demand.by_machine.values_mut().map(|pair| &mut pair[index])) {
            if reason == "no room" {
                if let Some(peak) = row.get::<_, Option<f64>>(4)? {
                    let floor = estimate.seconds.map(|_| estimate.gb).unwrap_or_default();
                    estimate.observed_ram(peak / 1024.);
                    estimate.gb = estimate.gb.max(floor);
                }
            } else if reason == "out of memory" {
                let booked = row.get::<_, u32>(3)?.div_ceil(1024);
                let next = memory::after_out_of_memory(booked);
                estimate.needed_gb = estimate.needed_gb.max(next);
                estimate.gb = estimate.gb.max(next);
                estimate.source = "after running out of RAM".into();
            }
        }
    }
    Ok(())
}

/// Only measured RAM peaks can end waiting jobs. An estimate above a limit still starts alone.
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
        // Only this job's physical peak is evidence of an impossible RAM requirement.
        let observed = db.query_row(
            "SELECT max(peak_memory_mb) FROM attempt WHERE job_id=? AND purpose='solve'
             AND requeued_why='no room' AND commit_retry_mb IS NULL AND refused_mb IS NULL",
            [&job.id],
            |r| r.get::<_, Option<i64>>(0),
        )?;
        let Some(observed) = observed.filter(|n| *n > i64::from(limit) * 1024) else { continue };
        let tx = db.transaction()?;
        let failure = MemoryError::TooLarge {
            earlier: true,
            request_mb: None,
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
