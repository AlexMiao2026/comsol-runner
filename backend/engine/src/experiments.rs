//! Queen owns the registry. Registration and allocation use the caller's submission transaction.

use crate::shared::Result;
use comsolq_shared::experiment::{Experiment, ExperimentSpec, code, machine_code};
use rusqlite::{Connection, OptionalExtension, Row, params};

pub mod link;

pub fn validate_project_name(name: &str) -> Result<()> {
    if matches!(name.trim(), "" | "." | "..") || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) {
        return Err("Give --project a single-line name without a path.".into());
    }
    Ok(())
}

pub fn register(db: &Connection, raw: &str, name: &str) -> Result<()> {
    let code = code(raw)?;
    validate_project_name(name)?;
    if name.trim() != name {
        return Err("Remove spaces at the start or end of the project name.".into());
    }
    if let Some((old_code, old_name)) = db
        .query_row("SELECT code,name FROM project_registry WHERE code=? OR name=?", [&code, name], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?
    {
        if old_code != code || !old_name.eq_ignore_ascii_case(name) {
            return Err(format!("{old_name} already uses {old_code}. Choose a different name or code.").into());
        }
    } else {
        db.execute("INSERT INTO project_registry(code,name) VALUES (?,?)", [&code, name])?;
    }
    Ok(())
}

pub fn set_machine(db: &Connection, id: &str, raw: &str) -> Result<()> {
    let code = machine_code(raw)?;
    if db
        .prepare_cached(
            "SELECT 1 FROM machine WHERE code=?1 AND id<>?2
         UNION ALL SELECT 1 FROM attempt WHERE machine_code=?1 AND machine_id<>?2",
        )?
        .exists([&code, id])?
    {
        return Err(format!("Another computer already uses or used {code}. Choose a different code.").into());
    }
    if db.execute("UPDATE machine SET code=? WHERE id=? AND removed_at IS NULL", [&code, id])? != 1 {
        return Err(format!("No computer called {id}.").into());
    }
    Ok(())
}

pub fn next_round(db: &Connection, raw: &str) -> Result<u32> {
    Ok(db.query_row(
        "SELECT coalesce(max(round),0)+1 FROM experiment WHERE project_id=(SELECT id FROM project_registry WHERE code=?)",
        [code(raw)?],
        |row| row.get(0),
    )?)
}

/// A new key takes the next number. An explicit number can also refer to an already keyed experiment.
fn number(
    explicit: Option<u32>,
    keyed: Option<u32>,
    key: Option<&str>,
    next: impl FnOnce() -> rusqlite::Result<u32>,
) -> Result<u32> {
    if let Some(known) = keyed {
        if explicit.is_some_and(|n| n != known) {
            return Err(format!("The key already uses number {known}.").into());
        }
        return Ok(known);
    }
    match (explicit, key) {
        (Some(n), _) => Ok(n),
        (None, None) => Ok(1),
        (None, Some(_)) => Ok(next()?),
    }
}

pub fn resolve(db: &Connection, spec: &ExperimentSpec, signature: &str) -> Result<i64> {
    spec.validate()?;
    let code = code(&spec.code)?;
    if !spec.name.is_empty() {
        register(db, &code, &spec.name)?;
    }
    let project: i64 = db
        .query_row("SELECT id FROM project_registry WHERE code=?", [&code], |row| row.get(0))
        .optional()?
        .ok_or_else(|| format!("Register project {code} before submitting an experiment."))?;
    let round = if spec.round == 0 { next_round(db, &code)? } else { spec.round };
    let keyed = db
        .query_row(
            "SELECT task FROM experiment WHERE project_id=? AND round=? AND task_key=?",
            params![project, round, spec.task_key],
            |row| row.get(0),
        )
        .optional()?;
    let task = number(spec.task, keyed, spec.task_key.as_deref(), || {
        db.query_row(
            "SELECT coalesce(max(task),0)+1 FROM experiment WHERE project_id=? AND round=?",
            params![project, round],
            |row| row.get(0),
        )
    })?;
    // A submission by number inherits the task key when adding a new parameter set.
    let existing_task: Option<Option<String>> = db
        .query_row(
            "SELECT task_key FROM experiment WHERE project_id=? AND round=? AND task=?",
            params![project, round, task],
            |row| row.get(0),
        )
        .optional()?;
    let task_key = existing_task.unwrap_or_else(|| spec.task_key.clone());
    if spec.task_key.is_some() && spec.task_key != task_key {
        return Err(format!("{code}{round}.{task} already defines another task.").into());
    }
    let keyed = db
        .query_row(
            "SELECT parameter_set FROM experiment WHERE project_id=? AND round=? AND task=? AND parameter_key=?",
            params![project, round, task, spec.parameter_key],
            |row| row.get(0),
        )
        .optional()?;
    let set = number(spec.parameter_set, keyed, spec.parameter_key.as_deref(), || {
        db.query_row(
            "SELECT coalesce(max(parameter_set),0)+1 FROM experiment WHERE project_id=? AND round=? AND task=?",
            params![project, round, task],
            |row| row.get(0),
        )
    })?;
    if let Some((id, key, old_signature)) = db.query_row(
        "SELECT id,parameter_key,input_signature FROM experiment WHERE project_id=? AND round=? AND task=? AND parameter_set=?",
        params![project, round, task, set],
        |row| Ok((row.get(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, String>(2)?)),
    ).optional()? {
        if signature != old_signature || (spec.parameter_key.is_some() && spec.parameter_key != key) {
            return Err(format!("{code}{round}.{task}.{set} already has different inputs or a different parameter key. Choose another parameter set.").into());
        }
        return Ok(id);
    }
    db.execute(
        "INSERT INTO experiment(project_id,round,task,parameter_set,task_key,parameter_key,input_signature)
         VALUES (?,?,?,?,?,?,?)",
        params![project, round, task, set, task_key, spec.parameter_key, signature],
    )?;
    Ok(db.last_insert_rowid())
}

pub fn from_row(row: &Row) -> rusqlite::Result<Option<Experiment>> {
    let Some(code) = row.get("project_code")? else { return Ok(None) };
    Ok(Some(Experiment::new(
        code,
        row.get("round")?,
        row.get("task")?,
        row.get("parameter_set")?,
        row.get("task_key")?,
        row.get("parameter_key")?,
        row.get("machine_code")?,
    )))
}

/// No machine means the unqualified experiment, including when an earlier attempt has ended.
pub fn read(db: &Connection, job_id: &str, machine: Option<&str>) -> Result<Option<Experiment>> {
    Ok(db
        .prepare_cached(
            "SELECT p.code AS project_code,e.round,e.task,e.parameter_set,e.task_key,e.parameter_key,
           (SELECT machine_code FROM attempt WHERE job_id=j.id AND purpose='solve' AND machine_id=?
            ORDER BY number DESC LIMIT 1) AS machine_code
         FROM job j LEFT JOIN experiment e ON e.id=j.experiment_id
         LEFT JOIN project_registry p ON p.id=e.project_id WHERE j.id=?",
        )?
        .query_row(params![machine, job_id], from_row)?)
}

pub fn current(db: &Connection, job_id: &str) -> Result<Option<Experiment>> {
    Ok(db
        .prepare_cached("SELECT * FROM current_experiment WHERE job_id=?")?
        .query_row([job_id], from_row)
        .optional()?
        .flatten())
}

#[cfg(test)]
mod tests;
