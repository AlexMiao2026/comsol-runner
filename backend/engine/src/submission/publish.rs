//! The engine checks for duplicates after compilation. Another submission may have finished meanwhile.

mod receipt;

use super::stage::{Batch, Run};
use crate::{
    engine, experiments, operations,
    shared::{Result, database::priority_code, history, now},
};
use comsolq_shared::{
    State,
    queue::{Fixed, Gpu, Priority},
    work::{Action, Changes, Choice, Report, Request, Tell},
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

struct Job {
    index: usize,
    experiment_id: Option<i64>,
    fixed: Fixed,
    priority: u8,
    retries: u32,
    supersedes: Option<String>,
}

fn settings(
    db: &Connection,
    run: &Run,
    change: &Changes,
    gpu: bool,
    root: &str,
    default_retries: u32,
) -> Result<(Fixed, u8, u32)> {
    let (current, priority, retries) = if let Some(old) = &run.previous {
        db.query_row(
            "SELECT asked_machine, asked_cores, asked_memory_mb, asked_gpu, priority, retry_limit
             FROM job j JOIN submission_source x ON x.submission_id=j.submission_id
             WHERE j.id = ?1 AND j.latest = 1 AND x.root = ?2 AND NOT EXISTS (SELECT 1 FROM job WHERE again_of = ?1)",
            params![old, root],
            |row| {
                Ok((
                    Fixed {
                        machine: row.get(0)?,
                        cores: row.get(1)?,
                        memory: row.get::<_, Option<u32>>(2)?.map(|n| n.div_ceil(1024)),
                        gpu: row.get::<_, Option<bool>>(3)?.map(|on| if on { Gpu::On } else { Gpu::Off }),
                    },
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| format!("{old} was replaced or its project changed. Check the job again."))?
    } else {
        (Fixed::default(), priority_code(Priority::Medium), default_retries)
    };
    let paired;
    let change = if let Some(target) = &run.target {
        paired = Changes { machine: Some(Choice::Fixed(target.clone())), ..change.clone() };
        &paired
    } else {
        change
    };
    let fixed = operations::choices(db, change, &current, gpu)?;
    if run.target.is_some() && run.target != fixed.machine {
        return Err("The selected computer changed during submission. Check the machine list and retry.".into());
    }
    let priority = change.priority.map_or(priority, priority_code);
    Ok((fixed, priority, change.retries.unwrap_or(retries)))
}

fn experiment_id(db: &Connection, run: &Run, new_round: &mut Option<u32>) -> Result<Option<i64>> {
    if let Some(previous) = &run.previous {
        return Ok(db.query_row("SELECT experiment_id FROM job WHERE id=?", [previous], |row| row.get(0))?);
    }
    let Some((spec, signature)) = &run.experiment else { return Ok(None) };
    if spec.round != 0 {
        return Ok(Some(experiments::resolve(db, spec, signature)?));
    }
    // All sweeps and device pairs in this submission reserve the same new round.
    let mut numbered = spec.clone();
    numbered.round = match *new_round {
        Some(round) => round,
        None => *new_round.insert(experiments::next_round(db, &spec.code)?),
    };
    Ok(Some(experiments::resolve(db, &numbered, signature)?))
}

fn choose(db: &Connection, batch: &Batch, change: &Changes, again: bool) -> Result<(Vec<Job>, Vec<String>)> {
    let default_retries = operations::default_retries(db)?;
    let mut used = HashSet::new();
    let mut new_round = None;
    let mut duplicates = Vec::new();
    let mut jobs = Vec::new();
    let select = "SELECT j.id, state, keep_model,
         EXISTS(SELECT 1 FROM file WHERE job_id = j.id AND category = 'results' AND state IN ('missing','deleted','bad')),
         EXISTS(SELECT 1 FROM file WHERE job_id = j.id AND category = 'model' AND state = 'ready'),
         j.asked_machine
         FROM job j WHERE latest = 1 AND state NOT IN ('failed', 'stopped')";
    let mut legacy = db.prepare_cached(&format!("{select} AND dedup_scope='' AND fingerprint=?"))?;
    // Auto can use an existing run on either host. A pinned request needs an actual match.
    // Linked history retains its legacy deduplication and is never superseded by a numbered submit.
    let mut numbered = db.prepare_cached(&format!(
        "{select} AND j.experiment_id=?1 AND j.experiment_link=0 AND (
           j.asked_machine IS ?2 OR (?2 IS NULL AND NOT ?3) OR (j.asked_machine IS NULL AND j.state<>'waiting' AND
             (SELECT machine_id FROM attempt WHERE job_id=j.id AND purpose='solve'
              ORDER BY number DESC LIMIT 1)=?2))
         ORDER BY j.asked_machine IS ?2 DESC, j.submission_id, j.run LIMIT 1"
    ))?;
    for (index, run) in batch.runs.iter().enumerate() {
        let script = &batch.scripts[run.script];
        let (fixed, priority, retries) =
            settings(db, run, change, script.settings.gpu, &batch.project.root, default_retries)?;
        let experiment_id = experiment_id(db, run, &mut new_round)?;
        let scope = experiment_id.map(|id| (id, fixed.machine.clone()));
        if !used.insert((scope, &run.fingerprint)) {
            if run.previous.is_some() {
                return Err("These jobs repeat the same work. Run them again separately.".into());
            }
            continue;
        }
        let mut supersedes = run.previous.clone();
        let mut rows = match experiment_id {
            Some(id) => numbered.query(params![id, fixed.machine, again])?,
            None => legacy.query([&run.fingerprint])?,
        };
        if let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let state: String = row.get(1)?;
            let new_model = run.keep && !row.get::<_, bool>(4)?;
            let missing = row.get::<_, bool>(3)?;
            if let Some(old) = &run.previous {
                if id != *old {
                    return Err(format!("{id} already has this work. Use comsolq again {id}.").into());
                }
            } else if state == "done" && (again || missing || new_model) {
                // A new Auto allocation must not replace an arbitrary pinned run.
                if experiment_id.is_none() || fixed.machine.is_some() || row.get::<_, Option<String>>(5)?.is_none() {
                    supersedes = Some(id);
                }
            } else {
                if run.keep && state != "done" && !row.get::<_, bool>(2)? {
                    return Err(format!("{id} already has this work. Use comsolq set {id} --keep-model.").into());
                }
                duplicates.push(id);
                continue;
            }
        }
        jobs.push(Job { index, experiment_id, fixed, priority, retries, supersedes });
    }
    Ok((jobs, duplicates))
}

fn supersede(tx: &Transaction, old: &str, replacement: bool) -> Result<()> {
    tx.execute(
        "UPDATE job SET latest = 0,
          state = CASE state WHEN 'waiting' THEN 'stopped' WHEN 'running' THEN 'stopping' ELSE state END,
          ended_at = CASE WHEN state = 'waiting' THEN ? ELSE ended_at END,
          paused_by = NULL, paused_why = NULL WHERE id = ?",
        params![now(), old],
    )?;
    if replacement {
        tx.execute(
            "WITH RECURSIVE earlier(id,submission_id) AS (
              SELECT id,submission_id FROM job WHERE id = ?
              UNION SELECT j.id,j.submission_id FROM earlier a JOIN job r ON r.id = a.id JOIN job j ON j.id = r.again_of
            )
            UPDATE message SET withdrawn_at = ? WHERE submission_id IN (SELECT submission_id FROM earlier)
             AND kind = 'ended' AND withdrawn_at IS NULL",
            params![old, now()],
        )?;
    }
    Ok(())
}

fn insert(
    tx: &Transaction,
    batch: &Batch,
    job: &Job,
    number: i64,
    id: &str,
    run_number: usize,
    place: i64,
) -> Result<()> {
    let run = &batch.runs[job.index];
    let script = &batch.scripts[run.script];
    let settings = &script.settings;
    let fixed = &job.fixed;
    if let Some(old) = &job.supersedes {
        supersede(tx, old, run.previous.is_some())?;
    }
    tx.execute(
        "INSERT INTO job (id,submission_id,run,name,script,study,kind,gpu_able,params,setup,fingerprint,
                          again_of,priority,place,asked_machine,asked_cores,asked_memory_mb,asked_gpu,keep_model,experiment_id,python,retry_limit)
         SELECT ?,?, ?,name,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,? FROM submission WHERE id = ?",
        params![
            id,
            number,
            i64::try_from(run_number)?,
            script.name,
            settings.study,
            settings.kind,
            settings.gpu,
            run.params,
            run.setup,
            run.fingerprint,
            run.previous,
            job.priority,
            place,
            fixed.machine,
            fixed.cores,
            fixed.memory.map(|n| i64::from(n) * 1024),
            fixed.gpu.map(|g| g == Gpu::On),
            run.keep,
            job.experiment_id,
            settings.python.as_ref().map(serde_json::to_string).transpose()?,
            job.retries,
            number
        ],
    )?;
    tx.execute(
        "INSERT INTO job_input (job_id,class,java_io,patterns,min_memory_mb) VALUES (?,?,?,?,?)",
        params![id, script.class, settings.java_io, serde_json::to_string(&settings.outputs)?, settings.minimum],
    )?;
    let staged = batch.folder.path().join("other").join(job.index.to_string());
    let other = batch.folder.path().join("ready/other");
    if run_number > 0 {
        fs::rename(&staged, other.join(id))?;
    }
    let mut record = tx.prepare_cached(
        "INSERT INTO file (submission_id,category,path,job_id,state,bytes) VALUES (?,'other',?,?,'ready',?)",
    )?;
    for (class, bytes) in &script.classes {
        let path = if run_number > 0 {
            format!("{id}/{class}")
        } else {
            fs::rename(staged.join(class), other.join(class))?;
            class.clone()
        };
        record.execute(params![number, path, id, i64::try_from(*bytes)?])?;
    }
    Ok(())
}

fn original_files(tx: &Transaction, batch: &Batch, number: i64, jobs: &[Job]) -> Result<()> {
    let mut used = HashSet::new();
    for job in jobs {
        let script = &batch.scripts[batch.runs[job.index].script];
        used.insert(script.name.to_lowercase());
        for input in &script.settings.inputs {
            let name = Path::new(input).file_name().ok_or("Missing input file name.")?;
            used.insert(name.to_string_lossy().to_lowercase());
        }
    }
    let mut record = tx.prepare_cached(
        "INSERT INTO file (submission_id,category,path,source,state,bytes,sha256) VALUES (?,'original',?,?,'ready',?,?)")?;
    for key in used {
        let file = &batch.originals[&key];
        let source = file.source.to_str().ok_or("An input path is not Unicode.")?;
        record.execute(params![number, file.name, source, i64::try_from(file.bytes)?, file.hash])?;
        fs::rename(
            batch.folder.path().join("original").join(&file.name),
            batch.folder.path().join("ready/original").join(&file.name),
        )?;
    }
    Ok(())
}

fn next(db: &Connection, batch: &Batch) -> Result<(i64, PathBuf)> {
    let mut number =
        db.query_row("SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'submission'),0) + 1", [], |r| {
            r.get::<_, i64>(0)
        })?;
    let root = batch.folder.path().parent().ok_or("Missing job folder.")?;
    loop {
        let folder = root.join(format!("J{number}"));
        // A crash between a rename and the SQLite commit may leave an unclaimed folder.
        match fs::symlink_metadata(&folder) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((number, folder)),
            Err(e) => return Err(e.into()),
            Ok(_) => number = number.checked_add(1).ok_or("No job numbers left.")?,
        }
    }
}

/// A single number is useful only when waiting for it covers exactly the repeated work.
fn repeated_id<'a>(db: &Connection, ids: &'a [String]) -> Result<Option<&'a str>> {
    if let [id] = ids {
        return Ok(Some(id));
    }
    let Some((batch, _)) = ids.first().and_then(|id| id.split_once('.')) else {
        return Ok(None);
    };
    if !ids.iter().all(|id| id.split_once('.').is_some_and(|(parent, _)| parent == batch)) {
        return Ok(None);
    }
    let count: i64 =
        db.query_row("SELECT count(*) FROM job WHERE submission_id = ?", [batch[1..].parse::<i64>()?], |row| {
            row.get(0)
        })?;
    Ok((count == i64::try_from(ids.len())?).then_some(batch))
}

fn title(batch: &Batch, jobs: &[Job]) -> Result<String> {
    let run = &batch.runs[jobs[0].index];
    let first = &batch.scripts[run.script].name;
    let count = jobs.iter().map(|job| batch.runs[job.index].script).collect::<HashSet<_>>().len();
    if count > 1 {
        return Ok(format!("{first} and {} more", count - 1));
    }
    let mut name = first.strip_suffix(".java").or_else(|| first.strip_suffix(".py")).unwrap_or(first).to_owned();
    if jobs.len() == 1 {
        for (key, value) in serde_json::from_str::<serde_json::Map<_, _>>(&run.params)? {
            name.push_str(&format!(" {key}={}", value.as_str().ok_or("Invalid parameter.")?));
        }
    }
    Ok(name)
}

fn describe(
    db: &Connection,
    ids: &[String],
    duplicates: &[String],
    message: &mut String,
    data: &mut serde_json::Value,
) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT j.id, j.asked_machine, m.code, e.*
         FROM json_each(?) selected JOIN job j ON j.id=selected.value
         JOIN current_experiment e ON e.job_id=j.id
         LEFT JOIN machine m ON m.id=j.asked_machine
         ORDER BY selected.key",
    )?;
    let mut rows = query.query([serde_json::to_string(&[ids, duplicates].concat())?])?;
    let mut experiments = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let asked: Option<String> = row.get(1)?;
        let target: Option<String> = row.get(2)?;
        let experiment = experiments::from_row(row)?.ok_or("Missing experiment.")?;
        message.push_str(&format!("\n{}  {id}", experiment.display_id));
        if experiment.machine_code.is_none() {
            message.push_str(&format!("  -> {}", target.as_deref().unwrap_or("Auto")));
        }
        experiments
            .push(json!({"id":id, "displayId":experiment.display_id, "experiment":experiment, "askedMachine":asked}));
    }
    if !experiments.is_empty() {
        data["experiments"] = experiments.into();
    }
    Ok(())
}

pub fn publish(
    db: &mut Connection,
    by: history::By<'_>,
    request: &Request,
    batch: Batch,
    state: &State,
    inputs: &comsolq_engine::schedule::Inputs,
) -> Result<Report> {
    let (change, name, tell, again) = match &request.action {
        Action::Submit(s) => (&s.change, s.name.as_deref(), s.tell, s.again),
        Action::Again { change, .. } => (change, None, Tell::End, true),
        _ => return Err("Expected a submission.".into()),
    };
    let tell = match tell {
        Tell::End => "end",
        Tell::Each => "each",
        Tell::First => "first",
    };
    let project = batch.project.display_name();
    let dry = request.context.dry_run;
    let receipt = receipt::Receipt::new(request, &batch)?;
    let tx = db.transaction()?;
    if let Some(receipt) = &receipt
        && let Some(report) = receipt.lookup(&tx, dry)?
    {
        return Ok(report);
    }
    let (jobs, duplicates) = choose(&tx, &batch, change, again)?;
    let mut repeated =
        if duplicates.is_empty() { String::new() } else { format!("Already submitted as {}.", duplicates.join(", ")) };
    if jobs.is_empty() {
        let id = repeated_id(&tx, &duplicates)?;
        let mut data = json!({"id":id,"jobs":[],"duplicates":duplicates});
        describe(&tx, &[], &duplicates, &mut repeated, &mut data)?;
        let mut report = Report { message: repeated, data, code: 0, undo: None };
        if let Some(receipt) = receipt {
            receipt.record(&tx, &mut report, dry)?;
            if !dry {
                tx.commit()?;
            }
        }
        return Ok(report);
    }
    for job in &jobs {
        let script = &batch.scripts[batch.runs[job.index].script];
        if let Some(python) = &script.settings.python {
            operations::python_target(&tx, python, &job.fixed, state)?;
        }
    }
    let name = match name {
        Some(name) if name.trim().is_empty() || name.chars().any(char::is_control) => {
            return Err("Give the job a name.".into());
        }
        Some(name) => name.to_owned(),
        None => title(&batch, &jobs)?,
    };
    let (number, folder) = next(&tx, &batch)?;
    let id = format!("J{number}");
    let count = jobs.len();
    let ids: Vec<_> = (1..=count).map(|n| if count == 1 { id.clone() } else { format!("{id}.{n}") }).collect();
    let verb = if dry { "would be submitted" } else { "submitted" };
    let many = if count == 1 { "run" } else { "runs" };
    let mut message = format!("{id} {verb}: {name}, {count} {many}, project {project}.");
    if !repeated.is_empty() {
        message.push_str(&format!(" {repeated}"));
    }
    let mut data = json!({"id":id,"jobs":ids,"duplicates":duplicates,"project":project,"name":name,"dryRun":dry});
    let path = folder.to_str().ok_or("Invalid job folder.")?;
    tx.execute(
        "INSERT INTO submission (id,name,project,agent,session,tell,machine_id,folder,submitted_at)
             VALUES (?,?,?,?,?,?,?,?,?)",
        params![number, name, project, by.who, request.context.session, tell, batch.machine, path, now()],
    )?;
    tx.execute("INSERT INTO submission_source (submission_id,root) VALUES (?,?)", params![number, batch.project.root])?;
    original_files(&tx, &batch, number, &jobs)?;
    // Active jobs keep their place if a Cutoff returns them to the queue.
    let place: i64 =
        tx.query_row("SELECT coalesce(max(place),0) FROM job WHERE ended_at IS NULL", [], |row| row.get(0))?;
    for (i, (id, job)) in ids.iter().zip(&jobs).enumerate() {
        insert(&tx, &batch, job, number, id, if count > 1 { i + 1 } else { 0 }, place + i as i64 + 1)?;
    }
    describe(&tx, &ids, &duplicates, &mut message, &mut data)?;
    let event = history::record(&tx, by, "submitted", &message, None)?;
    for (id, job) in ids.iter().zip(&jobs) {
        tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, id])?;
        if let Some(old) = &job.supersedes {
            tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, old])?;
        }
    }
    if dry {
        engine::preview(&tx, state, inputs, &mut data, &mut message, &ids)?;
    } else {
        message.push_str(&format!("\nnext: comsolq wait {id}"));
        for duplicate in &duplicates {
            message.push(' ');
            message.push_str(duplicate);
        }
    }
    let mut report = Report { message, data, code: 0, undo: None };
    if let Some(receipt) = receipt {
        receipt.record(&tx, &mut report, dry)?;
    }
    if dry {
        tx.rollback()?;
    } else {
        let ready = batch.folder.path().join("ready");
        fs::rename(&ready, &folder)?;
        if let Err(e) = tx.commit() {
            fs::rename(&folder, &ready)?;
            return Err(e.into());
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
