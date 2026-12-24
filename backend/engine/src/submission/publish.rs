//! The engine checks for duplicates after compilation. Another submission may have finished meanwhile.

use super::stage::{Batch, Run};
use crate::{
    engine, operations,
    shared::{Result, database::priority_code, history, now},
};
use comsolq_shared::{
    State,
    queue::{Fixed, Gpu, Priority},
    work::{Action, Changes, Report, Request, Tell},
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
    fixed: Fixed,
    priority: u8,
    supersedes: Option<String>,
}

fn settings(db: &Connection, run: &Run, change: &Changes, gpu: bool, root: &str) -> Result<(Fixed, u8)> {
    let (current, priority) = if let Some(old) = &run.previous {
        db.query_row(
            "SELECT asked_machine, asked_cores, asked_memory_mb, asked_gpu, priority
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
                ))
            },
        )
        .optional()?
        .ok_or_else(|| format!("{old} was replaced or its project changed. Check the job again."))?
    } else {
        (Fixed::default(), priority_code(Priority::Medium))
    };
    let fixed = operations::choices(db, change, &current, gpu)?;
    let priority = change.priority.map_or(priority, priority_code);
    Ok((fixed, priority))
}

fn choose(db: &Connection, batch: &Batch, change: &Changes, again: bool) -> Result<(Vec<Job>, Vec<String>)> {
    let mut used = HashSet::new();
    let mut duplicates = Vec::new();
    let mut jobs = Vec::new();
    let mut same = db.prepare_cached(
        "SELECT j.id, state, keep_model,
         EXISTS(SELECT 1 FROM file WHERE job_id = j.id AND category = 'results' AND state IN ('missing','deleted','bad')),
         EXISTS(SELECT 1 FROM file WHERE job_id = j.id AND category = 'model' AND state = 'ready')
         FROM job j WHERE fingerprint = ? AND latest = 1 AND state NOT IN ('failed', 'stopped')")?;
    for (index, run) in batch.runs.iter().enumerate() {
        let script = &batch.scripts[run.script];
        let (fixed, priority) = settings(db, run, change, script.settings.gpu, &batch.root)?;
        if !used.insert(&run.fingerprint) {
            if run.previous.is_some() {
                return Err("These jobs repeat the same work. Run them again separately.".into());
            }
            continue;
        }
        let mut supersedes = run.previous.clone();
        let mut rows = same.query([&run.fingerprint])?;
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
                supersedes = Some(id);
            } else {
                if run.keep && state != "done" && !row.get::<_, bool>(2)? {
                    return Err(format!("{id} already has this work. Use comsolq set {id} --keep-model.").into());
                }
                duplicates.push(id);
                continue;
            }
        }
        jobs.push(Job { index, fixed, priority, supersedes });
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
                          again_of,priority,place,asked_machine,asked_cores,asked_memory_mb,asked_gpu,keep_model)
         SELECT ?,?, ?,name,?,?,?,?,?,?,?,?,?,?,?,?,?,?,? FROM submission WHERE id = ?",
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
    let mut name = first.strip_suffix(".java").unwrap_or(first).to_owned();
    if jobs.len() == 1 {
        for (key, value) in serde_json::from_str::<serde_json::Map<_, _>>(&run.params)? {
            name.push_str(&format!(" {key}={}", value.as_str().ok_or("Invalid parameter.")?));
        }
    }
    Ok(name)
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
    let project = if let Some((_, path)) = batch.root.strip_prefix("helper:").and_then(|s| s.split_once(':')) {
        path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path)
    } else {
        Path::new(&batch.root).file_name().and_then(|s| s.to_str()).unwrap_or(&batch.root)
    };
    let tx = db.transaction()?;
    let (jobs, duplicates) = choose(&tx, &batch, change, again)?;
    let repeated =
        if duplicates.is_empty() { String::new() } else { format!("Already submitted as {}.", duplicates.join(", ")) };
    if jobs.is_empty() {
        let id = repeated_id(&tx, &duplicates)?;
        return Ok(Report {
            message: repeated,
            data: json!({"id":id,"jobs":[],"duplicates":duplicates}),
            code: 0,
            undo: None,
        });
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
    let dry = request.context.dry_run;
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
    tx.execute("INSERT INTO submission_source (submission_id,root) VALUES (?,?)", params![number, batch.root])?;
    original_files(&tx, &batch, number, &jobs)?;
    // Active jobs keep their place if a Cutoff returns them to the queue.
    let place: i64 =
        tx.query_row("SELECT coalesce(max(place),0) FROM job WHERE ended_at IS NULL", [], |row| row.get(0))?;
    let event = history::record(&tx, by, "submitted", &message, None)?;
    for (i, (id, job)) in ids.iter().zip(&jobs).enumerate() {
        insert(&tx, &batch, job, number, id, if count > 1 { i + 1 } else { 0 }, place + i as i64 + 1)?;
        tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, id])?;
        if let Some(old) = &job.supersedes {
            tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, old])?;
        }
    }
    if dry {
        engine::preview(&tx, state, inputs, &mut data, &mut message, &ids)?;
        tx.rollback()?;
    } else {
        let ready = batch.folder.path().join("ready");
        fs::rename(&ready, &folder)?;
        if let Err(e) = tx.commit() {
            fs::rename(&folder, &ready)?;
            return Err(e.into());
        }
        message.push_str(&format!("\nnext: comsolq wait {id}"));
        for duplicate in &duplicates {
            message.push(' ');
            message.push_str(duplicate);
        }
    }
    Ok(Report { message, data, code: 0, undo: None })
}
