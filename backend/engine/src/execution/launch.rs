//! Reserve the machine and the attempt together. A recovery never takes the launch path.

use super::{Monitor, record};
use crate::shared::{Result, now};
use comsolq_engine::runs::{
    transfer::{Entry, Manifest},
    worker::Spec,
};
use comsolq_engine::schedule::Start;
use rusqlite::{Connection, params};
use std::path::PathBuf;

pub(super) struct Run {
    pub monitor: Monitor,
    pub attempt: i64,
    pub spec: Spec,
    pub stop: Option<bool>,
    pub heard: u64,
}

/// A test queue stays a test queue across engine restarts, even when a caller forgets the environment.
pub fn check_mode(db: &Connection, replay: bool) -> Result<()> {
    let marked: bool = db.query_row("SELECT EXISTS (SELECT 1 FROM setting WHERE name='replay')", [], |r| r.get(0))?;
    if marked && !replay {
        return Err("This is a replay queue. Set COMSOLQ_REPLAY to its test program.".into());
    }
    if replay && !marked {
        if db.query_row("SELECT EXISTS (SELECT 1 FROM job_input)", [], |r| r.get::<_, bool>(0))? {
            return Err("This queue has real jobs. Use a new temporary folder for replay.".into());
        }
        db.execute("INSERT INTO setting VALUES ('replay','1')", [])?;
    }
    Ok(())
}

pub(super) fn reserve(
    db: &mut Connection,
    start: &Start,
    why: &str,
    usual: Option<f64>,
    gpu_before: Option<u64>,
    address: Option<&str>,
) -> Result<Option<Run>> {
    let tx = db.transaction()?;
    let id = &start.id;
    let changed = tx.execute(
        "UPDATE job SET state='running'
         WHERE id=?1 AND latest=1 AND state='waiting' AND paused_by IS NULL
         AND NOT EXISTS (SELECT 1 FROM setting WHERE name='queue_paused_by')
         AND NOT EXISTS (SELECT 1 FROM cutoff_holds WHERE job_id=?1)
         AND NOT EXISTS (SELECT 1 FROM attempt WHERE cutoff_id=?1 AND ended_at IS NULL)
         AND EXISTS (SELECT 1 FROM job_input WHERE job_id=?1)
         AND (asked_machine IS NULL OR asked_machine=?2)
         AND EXISTS (SELECT 1 FROM machine WHERE id=?2 AND address IS ?3 AND paused_by IS NULL AND removed_at IS NULL
                     AND (address IS NULL OR EXISTS (SELECT 1 FROM setting WHERE name='helper:'||?2)))
         AND NOT EXISTS (SELECT 1 FROM job old WHERE old.state IN ('running','stopping')
                         AND (old.id=job.again_of OR (old.fingerprint=job.fingerprint AND old.dedup_scope=job.dedup_scope)))
         AND NOT EXISTS (SELECT 1 FROM job old JOIN attempt a ON a.job_id=old.id
                         WHERE old.experiment_id=job.experiment_id AND a.machine_id=?2
                         AND a.purpose='solve' AND a.ended_at IS NULL)",
        params![id, start.machine, address],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let number: u32 =
        tx.query_row("SELECT coalesce(max(number),0)+1 FROM attempt WHERE job_id=?", [id], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO attempt(job_id,number,machine_id,why,cores,memory_mb,memory_from,gpu,expected_s,started_at,initial_memory_mb)
         VALUES (?,?,?,?,?,?,?,?,?,?,?6)",
        params![
            id,
            number,
            start.machine,
            why,
            start.cores,
            i64::from(start.memory) * 1024,
            start.memory_from,
            start.gpu,
            usual,
            now()
        ],
    )?;
    let attempt = tx.last_insert_rowid();
    let (folder, batch, token): (String, bool, String) = tx.query_row(
        "SELECT s.folder, j.run>0, hex(randomblob(16))
         FROM submission s JOIN job j ON s.id=j.submission_id WHERE j.id=?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let mut work = PathBuf::from(&folder).join("other");
    if batch {
        work.push(id);
    }
    work.push(format!("attempt-{number}"));
    let group = format!("comsolq-{token}");
    #[cfg(windows)]
    let group = format!(r"Local\{group}");
    tx.execute(
        "INSERT INTO run_control(attempt_id,group_name,folder,gpu_before_mb) VALUES (?,?,?,?)",
        params![
            attempt,
            group,
            work.to_str().ok_or("Invalid run folder.")?,
            gpu_before.map(i64::try_from).transpose()?
        ],
    )?;
    let run = read(&tx, attempt, false)?;
    record(&tx, id, "started", &format!("{id} started. {why}"))?;
    tx.commit()?;
    Ok(Some(run))
}

pub(super) fn recover(db: &Connection) -> Result<Vec<Run>> {
    let mut query = db.prepare(
        "SELECT a.id FROM attempt a JOIN machine m ON m.id=a.machine_id
         JOIN job_input i ON i.job_id=a.job_id
         WHERE a.ended_at IS NULL AND a.purpose='solve' AND m.removed_at IS NULL
           AND (m.address IS NULL OR EXISTS (SELECT 1 FROM setting WHERE name='helper:'||m.id))",
    )?;
    let mut rows = query.query([])?;
    let mut runs = vec![];
    while let Some(row) = rows.next()? {
        runs.push(resume(db, row.get(0)?)?);
    }
    Ok(runs)
}

pub(super) fn resume(db: &Connection, attempt: i64) -> Result<Run> {
    read(db, attempt, true)
}

/// A batch can contain different scripts. Pin only this member's original files.
fn python_originals(db: &Connection, id: &str) -> Result<Manifest> {
    let mut query = db.prepare_cached(
        "SELECT 'original/' || f.path, f.bytes, f.sha256
         FROM job j JOIN file f ON f.submission_id=j.submission_id
         WHERE j.id=? AND f.category='original' AND f.state='ready'
           AND f.path IN (SELECT j.script UNION ALL SELECT value FROM json_each(j.python,'$.inputs'))
         ORDER BY f.path",
    )?;
    let mut rows = query.query([id])?;
    let mut files = Manifest::new();
    while let Some(row) = rows.next()? {
        files.push(Entry { path: row.get(0)?, bytes: u64::try_from(row.get::<_, i64>(1)?)?, sha256: row.get(2)? });
    }
    Ok(files)
}

fn read(db: &Connection, attempt: i64, resume: bool) -> Result<Run> {
    let mut query = db.prepare_cached(
        "SELECT j.*, i.class, i.java_io, i.patterns, i.force_stop OR a.cutoff_id IS NOT NULL AS force_stop,
                s.folder, c.folder AS work, c.group_name,
                a.number, a.cores, a.gpu, coalesce(a.initial_memory_mb,a.memory_mb) AS budget_mb, a.pid, a.pid_started_at, m.comsol_path,
                a.heard,a.machine_id,m.address IS NOT NULL AS remote,
                a.started_at,a.frozen_at,a.frozen_s,a.steps_done,a.request_mb,a.first_solve_mb,
                a.peak_memory_mb,a.peak_reserved_mb,a.stage,c.gpu_before_mb,c.pressure_stop,
                (SELECT count(*) FROM attempt old WHERE old.job_id=a.job_id AND old.machine_id=a.machine_id
                  AND old.purpose='solve' AND old.cutoff_id IS NULL) AS starts_here
         FROM attempt a JOIN run_control c ON a.id=c.attempt_id JOIN job j ON j.id=a.job_id
         JOIN job_input i ON j.id=i.job_id JOIN submission s ON s.id=j.submission_id
         JOIN machine m ON m.id=a.machine_id
         WHERE a.id=? AND a.ended_at IS NULL AND j.state IN ('running','stopping')",
    )?;
    let mut rows = query.query([attempt])?;
    let row = rows.next()?.ok_or_else(|| format!("The controls for attempt {attempt} are missing."))?;
    // The page spells out the units. COMSOL needs the original brackets and argument order.
    let params = serde_json::from_str::<serde_json::Map<_, _>>(&row.get::<_, String>("params")?)?
        .into_iter()
        .map(|(key, value)| Ok((key, value.as_str().ok_or("Invalid parameter.")?.to_owned())))
        .collect::<Result<_>>()?;
    let identity = match (row.get::<_, Option<u32>>("pid")?, row.get::<_, Option<i64>>("pid_started_at")?) {
        (Some(pid), Some(created)) => (pid, u64::try_from(created)?),
        (None, None) => (0, 0),
        _ => return Err("The process identity is incomplete.".into()),
    };
    let id: String = row.get("id")?;
    let machine: String = row.get("machine_id")?;
    let python = row.get::<_, Option<String>>("python")?.as_deref().map(serde_json::from_str).transpose()?;
    let spec = Spec {
        display_id: crate::experiments::read(db, &id, Some(&machine))?.map(|e| e.display_id),
        python_originals: if python.is_some() { python_originals(db, &id)? } else { vec![] },
        id,
        folder: row.get::<_, String>("folder")?.into(),
        work: row.get::<_, String>("work")?.into(),
        group: row.get("group_name")?,
        number: row.get("number")?,
        comsol: row.get::<_, String>("comsol_path")?.into(),
        class: row.get("class")?,
        script: row.get("script")?,
        kind: row.get("kind")?,
        study: row.get("study")?,
        params,
        patterns: serde_json::from_str(&row.get::<_, String>("patterns")?)?,
        cores: row.get("cores")?,
        gpu: row.get("gpu")?,
        gpu_able: row.get("gpu_able")?,
        java_io: row.get("java_io")?,
        keep_model: python.is_none() && row.get("keep_model")?,
        python,
        resume: resume.then_some(identity),
    };
    let stop = (row.get::<_, String>("state")? == "stopping").then_some(row.get("force_stop")?);
    Ok(Run {
        attempt,
        monitor: Monitor::load(db, row, attempt, spec.python.is_some())?,
        spec,
        stop,
        heard: u64::try_from(row.get::<_, i64>("heard")?)?,
    })
}
