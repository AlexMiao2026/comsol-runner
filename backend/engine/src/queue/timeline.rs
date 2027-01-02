//! History is independent of the scheduler's recent submissions and current computer list.

use super::{KIND, read::job_state};
use crate::shared::{Result, history};
use comsolq_shared::queue::{JobState, RunCounts, RunRecord, Timeline};
use comsolq_shared::work::{Report, valid_job_id};
use comsolq_shared::{Answer, OWNER, words};
use rusqlite::{Connection, Row, Transaction, params};
use std::collections::{BTreeMap, HashSet};

#[cfg(test)]
mod tests;

const PAGE: i64 = 60;
const UNASSIGNED: &str = "Unassigned";
// Both counts in an untrusted export can determine how many rows the windows allocate.
const IMPORT_CORES: std::ops::RangeInclusive<u32> = 1..=4096;

pub struct Counts {
    pub all: RunCounts,
    pub projects: BTreeMap<String, RunCounts>,
}

pub fn counts(db: &Connection) -> Result<Counts> {
    let mut query = db.prepare_cached(
        "SELECT project, state, count(*) FROM (
           SELECT s.project, j.state FROM job j JOIN submission s ON s.id = j.submission_id
           WHERE j.ended_at IS NOT NULL
           UNION ALL
           SELECT json_extract(imported, '$.project'), json_extract(imported, '$.state')
           FROM timeline WHERE source > ''
         ) GROUP BY project, state",
    )?;
    let mut rows = query.query([])?;
    let mut counts = Counts { all: RunCounts::default(), projects: BTreeMap::new() };
    while let Some(row) = rows.next()? {
        let project = counts.projects.entry(row.get("project")?).or_default();
        let count = u64::try_from(row.get::<_, i64>(2)?)?;
        let state = job_state(row)?;
        for totals in [project, &mut counts.all] {
            match state {
                JobState::Done => totals.done += count,
                JobState::Failed => totals.failed += count,
                JobState::Stopped => totals.stopped += count,
                _ => return Err("Run history contains an unfinished job.".into()),
            }
        }
    }
    Ok(counts)
}

/// Limit the index read before looking up jobs and attempts. An imported ID may also be a local ID.
const DETAILS: &str = "
    SELECT r.id, r.ended_at, r.imported, j.name, j.script, j.state, j.priority, s.project,
           p.code AS project_code, e.round, e.task, e.parameter_set, e.task_key, e.parameter_key, a.machine_code,
           a.machine_id, m.name AS machine_name, m.cores AS machine_cores, m.system, a.cores, a.started_at,
           EXISTS(SELECT 1 FROM setting WHERE name='replay') AS replay
    FROM recent r
    LEFT JOIN job j ON r.source='' AND j.id=r.id
    LEFT JOIN submission s ON s.id=j.submission_id
    LEFT JOIN experiment e ON e.id=j.experiment_id
    LEFT JOIN project_registry p ON p.id=e.project_id
    LEFT JOIN attempt a ON a.id=(
      SELECT id FROM attempt WHERE job_id=j.id AND purpose='solve' ORDER BY number DESC LIMIT 1
    ) AND a.cutoff_id IS NULL
    LEFT JOIN machine m ON m.id=a.machine_id
    ORDER BY r.ended_at DESC, r.source, r.id";

fn local(row: &Row, source: String, state: JobState) -> Result<RunRecord> {
    let machine = row.get::<_, Option<String>>("machine_id")?.unwrap_or_default();
    let machine_name = row
        .get::<_, Option<String>>("machine_name")?
        .unwrap_or_else(|| if machine.is_empty() { UNASSIGNED.into() } else { machine.clone() });
    Ok(RunRecord {
        python: comsolq_shared::python::is_script(row.get::<_, String>("script")?),
        experiment: crate::experiments::from_row(row)?,
        source,
        id: row.get("id")?,
        name: row.get("name")?,
        project: row.get("project")?,
        machine,
        machine_name,
        machine_cores: row.get("machine_cores")?,
        system: row.get("system")?,
        priority: Some(crate::shared::database::priority(row)?),
        cores: row.get("cores")?,
        start_ms: row.get("started_at")?,
        end_ms: row.get("ended_at")?,
        state,
        replay: row.get("replay")?,
    })
}

/// Snapshot the interrupted solve before its job can be edited or assigned to another computer.
pub fn interrupted(tx: &Transaction, attempt: i64) -> Result<()> {
    let mut query = tx.prepare_cached(
        "SELECT j.id, j.name, j.script, j.priority, s.project, a.number, a.ended_at, a.machine_id,
                p.code AS project_code, e.round, e.task, e.parameter_set, e.task_key, e.parameter_key, a.machine_code,
                m.name AS machine_name, m.cores AS machine_cores, m.system, a.cores, a.started_at,
                EXISTS(SELECT 1 FROM setting WHERE name='replay') AS replay
         FROM attempt a JOIN job j ON j.id=a.job_id JOIN submission s ON s.id=j.submission_id
         LEFT JOIN experiment e ON e.id=j.experiment_id
         LEFT JOIN project_registry p ON p.id=e.project_id
         JOIN machine m ON m.id=a.machine_id WHERE a.id=? AND a.cutoff_id IS NOT NULL",
    )?;
    let mut rows = query.query([attempt])?;
    let row = rows.next()?.ok_or("Missing interrupted attempt.")?;
    let source = format!("Attempt {}", row.get::<_, u32>("number")?);
    let run = local(row, source, JobState::Stopped)?;
    tx.execute(
        "INSERT INTO timeline(source,id,ended_at,imported) VALUES (?,?,?,?)",
        params![run.source, run.id, run.end_ms, serde_json::to_string(&run)?],
    )?;
    Ok(())
}

pub fn page(db: &Connection, offset: u64) -> Result<Timeline> {
    let total = db.prepare_cached("SELECT count(*) FROM timeline")?.query_row([], |r| r.get::<_, i64>(0))? as u64;
    let mut runs = Vec::new();
    if offset >= total {
        return Ok(Timeline { total, runs });
    }
    let mut query = db.prepare_cached(&format!(
        "WITH recent AS (SELECT * FROM timeline ORDER BY ended_at DESC,source,id LIMIT ? OFFSET ?) {DETAILS}"
    ))?;
    runs = records(query.query([PAGE, i64::try_from(offset)?])?)?;
    Ok(Timeline { total, runs })
}

fn records(mut rows: rusqlite::Rows<'_>) -> Result<Vec<RunRecord>> {
    let mut runs = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(json) = row.get::<_, Option<String>>("imported")? {
            runs.push(serde_json::from_str(&json)?);
            continue;
        }
        runs.push(local(row, String::new(), job_state(row)?)?);
    }
    Ok(runs)
}

// Look up only the final solve, as in DETAILS. An interrupted attempt has its own snapshot.
const TIMED: &str = "
    SELECT t.*, CASE WHEN t.source='' THEN a.started_at ELSE json_extract(t.imported,'$.startMs') END AS start
    FROM timeline t
    LEFT JOIN attempt a ON t.source='' AND a.id=(
      SELECT id FROM attempt WHERE job_id=t.id AND purpose='solve' ORDER BY number DESC LIMIT 1
    ) AND a.cutoff_id IS NULL";

pub fn periods(db: &Connection) -> Result<Answer> {
    let mut query = db.prepare_cached(&format!(
        "WITH timed AS ({TIMED}) SELECT start,ended_at FROM timed WHERE start IS NOT NULL ORDER BY start"
    ))?;
    let mut rows = query.query([])?;
    let mut spans: Vec<(i64, i64)> = Vec::new();
    while let Some(row) = rows.next()? {
        let (start, end) = (row.get(0)?, row.get(1)?);
        if let Some(last) = spans.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            spans.push((start, end));
        }
    }
    reply(serde_json::to_value(spans)?)
}

pub fn range(db: &Connection, from: i64, until: i64, offset: u64) -> Result<Answer> {
    const CHUNK: i64 = 256;
    let mut query = db.prepare_cached(&format!(
        "WITH timed AS ({TIMED} WHERE t.ended_at >= ?1), recent AS (
            SELECT * FROM timed WHERE start <= ?2 ORDER BY ended_at DESC,source,id LIMIT ?3 OFFSET ?4
         ) {DETAILS}"
    ))?;
    let mut runs = records(query.query(params![from, until, CHUNK + 1, i64::try_from(offset)?])?)?;
    let more = runs.len() > CHUNK as usize;
    runs.truncate(CHUNK as usize);
    reply(serde_json::json!({"runs":runs,"more":more}))
}

fn reply(data: serde_json::Value) -> Result<Answer> {
    Ok(Answer::Report(Box::new(Report { message: String::new(), data, code: 0, undo: None })))
}

pub fn report(db: &Connection, offset: u64) -> Result<Answer> {
    reply(serde_json::to_value(page(db, offset)?)?)
}

fn text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn label(source: &str) -> bool {
    text(source) && source.trim() == source && source.chars().count() <= 64
}

fn attempt_label(source: &str) -> bool {
    source
        .strip_prefix("Attempt ")
        .is_some_and(|number| number.parse::<u32>().is_ok_and(|n| n > 0 && n.to_string() == number))
}

fn copied_attempt(source: &str) -> bool {
    source.rsplit_once(" · ").is_some_and(|(prefix, suffix)| label(prefix) && attempt_label(suffix))
}

fn valid(run: &RunRecord) -> bool {
    let assigned = match (run.start_ms, run.cores) {
        (Some(start), Some(cores)) => {
            (0..=run.end_ms).contains(&start)
                && IMPORT_CORES.contains(&cores)
                && text(&run.machine)
                && run.machine_cores.is_none_or(|n| IMPORT_CORES.contains(&n))
                && run.system.as_deref().is_none_or(text)
        }
        (None, None) => {
            run.machine.is_empty()
                && run.machine_name == UNASSIGNED
                && run.machine_cores.is_none()
                && run.system.is_none()
        }
        _ => false,
    };
    assigned
        && run.experiment.as_ref().is_none_or(|experiment| {
            experiment.validate().is_ok() && experiment.machine_code.is_some() == run.start_ms.is_some()
        })
        && (run.source.is_empty() || label(&run.source) || copied_attempt(&run.source))
        && valid_job_id(&run.id)
        && text(&run.name)
        && text(&run.project)
        && text(&run.machine_name)
        && matches!(run.state, JobState::Done | JobState::Failed | JobState::Stopped)
        && (0..=253_402_300_799_999).contains(&run.end_ms) // Through year 9999.
}

/// Publish the new first page only after the whole import succeeds. No queue, worker or file changes.
pub fn import(
    db: &mut Connection,
    by: history::By,
    source: String,
    mut timeline: Timeline,
) -> Result<(Answer, Option<Timeline>)> {
    let refused = |reason: &str| Ok((Answer::refused(reason), None));
    if by.who != OWNER {
        return refused("Only the owner can import run history on the queue computer.");
    }
    if !label(&source) {
        return refused("Give the source a distinct label of 1 to 64 characters without surrounding spaces.");
    }
    if attempt_label(&source) || copied_attempt(&source) {
        return refused("Choose a source without a reserved attempt number.");
    }
    if timeline.total != timeline.runs.len() as u64 {
        return refused("Use the complete output of comsolq timeline --json.");
    }
    let mut seen = HashSet::new();
    for run in &timeline.runs {
        if !valid(run) || !seen.insert((&run.source, &run.id)) {
            return refused("The timeline contains an invalid or repeated run. Nothing changed.");
        }
    }
    let tx = db.transaction()?;
    let mut added = 0;
    let mut enriched = 0;
    let mut skipped = 0;
    for run in &mut timeline.runs {
        if run.source.is_empty() {
            run.source.clone_from(&source);
        } else if attempt_label(&run.source) {
            run.source = format!("{source} · {}", run.source);
        } else {
            skipped += 1;
            continue;
        }
        let json = serde_json::to_string(run)?;
        let inserted = tx
            .prepare_cached(
                "INSERT INTO timeline(source,id,ended_at,imported) VALUES (?,?,?,?)
             ON CONFLICT(source,id) DO NOTHING",
            )?
            .execute(params![run.source, run.id, run.end_ms, json])?;
        if inserted == 0 {
            let previous: String = tx
                .prepare_cached("SELECT imported FROM timeline WHERE source=? AND id=?")?
                .query_row(params![run.source, run.id], |r| r.get(0))?;
            let mut saved: RunRecord = serde_json::from_str(&previous)?;
            // Older exports omit these fields. Missing values can be filled, never replaced or removed.
            let missing = saved.machine_cores.is_none() && run.machine_cores.is_some()
                || saved.system.is_none() && run.system.is_some()
                || saved.priority.is_none() && run.priority.is_some()
                || saved.experiment.is_none() && run.experiment.is_some();
            saved.experiment = saved.experiment.or_else(|| run.experiment.clone());
            run.experiment = run.experiment.take().or_else(|| saved.experiment.clone());
            saved.priority = saved.priority.or(run.priority);
            run.priority = run.priority.or(saved.priority);
            saved.machine_cores = saved.machine_cores.or(run.machine_cores);
            saved.system = saved.system.or_else(|| run.system.clone());
            run.machine_cores = run.machine_cores.or(saved.machine_cores);
            run.system = run.system.take().or_else(|| saved.system.clone());
            if saved != *run {
                return refused(&format!("{} already has a different {}. Nothing changed.", source, run.id));
            }
            if missing {
                tx.prepare_cached("UPDATE timeline SET imported=? WHERE source=? AND id=?")?.execute(params![
                    serde_json::to_string(run)?,
                    run.source,
                    run.id
                ])?;
                enriched += 1;
            }
        }
        added += inserted;
    }
    let mut message = format!("Imported {} from {source}.", words::plural(added as i64, "run"));
    if enriched > 0 {
        message.push_str(&format!(" Added missing details to {}.", words::plural(enriched, "run")));
    }
    if skipped > 0 {
        message.push_str(&format!(" Skipped {} from other sources.", words::plural(skipped, "run")));
    }
    let recent = if added > 0 || enriched > 0 {
        history::record(&tx, by, KIND, &message, None)?;
        Some(page(&tx, 0)?)
    } else {
        None
    };
    tx.commit()?;
    Ok((Answer::done(message, None), recent))
}
