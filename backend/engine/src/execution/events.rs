//! Only the still-open attempt may change a job. Its last update also delivers the end message.

use super::{
    checks::Checks,
    record,
    retry::{self, Outcome},
};
use crate::operations;
use crate::shared::{Result, seconds};
use comsolq_engine::runs::logs::Progress;
pub use comsolq_engine::runs::worker::remote::Update;
use comsolq_engine::runs::worker::{Artifact, End, Event};
use rusqlite::{OptionalExtension, Transaction, params};

pub enum Change {
    None,
    Progress { id: String, done: u32, total: Option<u32>, percent: Option<u8> },
    Usage,
    Stage,
    Ended,
}

#[cfg(test)]
pub(super) fn save(db: &mut rusqlite::Connection, attempt: i64, update: &Update) -> Result<Change> {
    let tx = db.transaction()?;
    let change = apply(&tx, attempt, update, crate::shared::now(), false)?;
    tx.commit()?;
    Ok(change)
}

pub(super) fn confirmation(reason: &str, stopping: bool) -> String {
    let what = if stopping { "The stop" } else { "The worker's status" };
    format!("{what} needs confirmation. {reason} The queue will check again.")
}

pub(super) fn apply(tx: &Transaction, attempt: i64, update: &Update, time: i64, receipt: bool) -> Result<Change> {
    let Some((id, stage)) = tx
        .query_row(
            "SELECT a.job_id,a.stage FROM attempt a JOIN run_control c ON c.attempt_id=a.id
         WHERE a.id=? AND a.ended_at IS NULL",
            [attempt],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(Change::None);
    };
    let change = match update {
        Update::Event(Event::Started { pid, created }) => {
            tx.execute(
                "UPDATE attempt SET pid=?,pid_started_at=? WHERE id=? AND pid IS NULL",
                params![pid, i64::try_from(*created)?, attempt],
            )?;
            Change::None
        }
        Update::Event(Event::Progress { progress, percent }) if stage == "start" || stage == "run" => {
            let change = progress_at(tx, attempt, &id, progress, percent.map(|p| p.min(99)), time)?;
            if stage == "start" && (progress.started || progress.all_done) {
                advance(tx, attempt, &id, "run")?
            } else {
                change
            }
        }
        Update::Event(Event::Collecting) if stage == "start" || stage == "run" => advance(tx, attempt, &id, "collect")?,
        Update::Event(_) => Change::None,
        Update::Unconfirmed { reason, .. } => {
            let stopping = tx.query_row(
                "SELECT j.state='stopping' OR c.pressure_stop IS NOT NULL FROM run_control c
                 JOIN attempt a ON a.id=c.attempt_id JOIN job j ON j.id=a.job_id WHERE a.id=?",
                [attempt],
                |r| r.get(0),
            )?;
            record(tx, &id, "warning", &format!("{id} {}", confirmation(reason, stopping)))?;
            Change::Stage
        }
        Update::DeliveryBlocked(error) => {
            record(
                tx,
                &id,
                "warning",
                &format!("{id} cannot save the helper's files. {error} Retrying automatically."),
            )?;
            Change::None
        }
        Update::End(end) => {
            finish(tx, attempt, &id, &stage, end, time)?;
            // A completed remote run keeps its key until the helper confirms cleanup.
            if !receipt {
                tx.execute("DELETE FROM run_control WHERE attempt_id=?", [attempt])?;
            }
            Change::Ended
        }
    };
    Ok(change)
}

fn advance(tx: &Transaction, attempt: i64, id: &str, stage: &str) -> Result<Change> {
    tx.execute("UPDATE attempt SET stage=? WHERE id=?", params![stage, attempt])?;
    record(tx, id, "stage", &format!("{id} entered the {stage} stage."))?;
    Ok(Change::Stage)
}

fn progress_at(
    tx: &Transaction,
    attempt: i64,
    id: &str,
    p: &Progress,
    percent: Option<u8>,
    time: i64,
) -> Result<Change> {
    let (prior, start, gpu, frozen, python): (u32, i64, bool, f64, bool) = tx.query_row(
        "SELECT a.steps_done,a.started_at,a.gpu,a.frozen_s,j.python IS NOT NULL
         FROM attempt a JOIN job j ON j.id=a.job_id WHERE a.id=?",
        [attempt],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let alert = !python && Checks { attempt, job: id }.log(tx, p, gpu)?;
    let peak = i64::try_from(p.peak_memory_mb)?;
    let reserved = i64::try_from(p.peak_reserved_mb)?;
    let first = peak;
    let first = (!python && p.first_solve_over && first > 0).then_some(first);
    tx.execute(
        "UPDATE attempt SET steps_done=max(steps_done,?1),steps_total=coalesce(?2,steps_total),
         percent=CASE WHEN ?3 IS NULL THEN percent ELSE max(coalesce(percent,0),?3) END,
         peak_memory_mb=nullif(max(coalesce(peak_memory_mb,0),?4),0),
         peak_reserved_mb=nullif(max(coalesce(peak_reserved_mb,0),?5),0),
         first_solve_mb=coalesce(first_solve_mb,?6),used_cudss=CASE WHEN ?7 IS NOT NULL THEN max(coalesce(used_cudss,0),?7) END,
         cpu_seconds=coalesce(?9,cpu_seconds)
         WHERE id=?8",
        params![p.done, p.total, percent, peak, reserved, first, (!python).then_some(p.used_cudss), attempt, p.cpu_seconds],
    )?;
    if !python && (p.elements.is_some() || p.unknowns.is_some()) {
        tx.execute(
            "UPDATE job SET elements=coalesce(?1,elements),unknowns=nullif(max(coalesce(unknowns,0),coalesce(?2,0)),0)
             WHERE id=?3 AND ((?1 IS NOT NULL AND elements IS NOT ?1) OR ?2>coalesce(unknowns,0))",
            params![p.elements.map(i64::try_from).transpose()?, p.unknowns.map(i64::try_from).transpose()?, id],
        )?;
    }
    if !python && p.done > prior {
        // Several steps can arrive together, especially on recovery. Only the last boundary was observed.
        let previous: f64 =
            tx.query_row("SELECT coalesce(sum(seconds),0.) FROM step WHERE attempt_id=?", [attempt], |r| r.get(0))?;
        let time = time.max(start);
        tx.execute(
            "INSERT INTO step VALUES (?,?,?,?,?)",
            params![
                attempt,
                p.done,
                time,
                (seconds(time - start) - frozen - previous).max(0.),
                (p.iterations > 0).then_some(p.iterations)
            ],
        )?;
    }
    if alert {
        return Ok(Change::Stage);
    }
    Ok(Change::Progress { id: id.to_owned(), done: p.done, total: p.total, percent })
}

fn finish(tx: &Transaction, attempt: i64, id: &str, stage: &str, end: &End, time: i64) -> Result<()> {
    let (submission, start, python): (i64, i64, bool) = tx.query_row(
        "SELECT j.submission_id,a.started_at,j.python IS NOT NULL FROM job j JOIN attempt a ON j.id=a.job_id WHERE a.id=?",
        [attempt],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let time = time.max(start);
    let outcome = retry::outcome(tx, attempt, end, python)?;
    let interrupted = matches!(outcome, Outcome::Interrupted);
    let (state, error, memory, requeue) = match outcome {
        Outcome::Done => ("done", None, None, None),
        Outcome::Failed(error) => ("failed", Some(error), None, None),
        Outcome::Memory(failure) => ("failed", Some(failure.message_for(python)), Some(failure), None),
        Outcome::Stopped => ("stopped", None, None, None),
        Outcome::Retry(reason) => ("waiting", None, None, Some(reason)),
        Outcome::RetryCommit { peak_mb, cap_mb } => {
            Checks { attempt, job: id }.notify_memory(
                tx,
                &format!(
                    "{} Queued for one retry from the start. See script.log.",
                    operations::MemoryError::allocation(peak_mb, cap_mb)
                ),
            )?;
            ("waiting", None, None, Some("out of memory"))
        }
        Outcome::Interrupted => ("waiting", None, None, Some("restart")),
    };
    // Only a failure consumes the job budget. A Cutoff also restarts, with its own handover.
    let problem = end.files.iter().find_map(|f| f.problem.as_deref());
    let retry_error = requeue.filter(|_| !interrupted).map(|reason| end.error.as_deref().or(problem).unwrap_or(reason));
    let checked = state == "done" || ((state == "failed" || retry_error.is_some()) && problem.is_some());
    if checked && stage != "check" {
        advance(tx, attempt, id, "check")?;
    }
    tx.execute(
        "UPDATE attempt SET exit_code=?1,ended_at=?2,percent=CASE WHEN ?3 THEN 100 ELSE percent END,
         frozen_s=frozen_s+max(0,?2-coalesce(frozen_at,?2))/1000., frozen_at=NULL, requeued_why=?4,
         cutoff_id=CASE WHEN ?6 THEN cutoff_id END, retry_error=?7 WHERE id=?5",
        params![end.exit, time, state == "done", requeue, attempt, interrupted, retry_error],
    )?;
    let mut detail = error.as_ref().map(|_| format!("Stage: {}.", if checked { "check" } else { stage }));
    if let Some(failure) = memory {
        detail = Some(failure.detail(detail)?);
    }
    tx.execute(
        "UPDATE job SET state=?,ended_at=?,error_title=?,error_detail=? WHERE id=?",
        params![state, requeue.is_none().then_some(time), error, detail, id],
    )?;
    tx.execute(
        "UPDATE warning SET cleared_at=max(raised_at,?) WHERE attempt_id=? AND cleared_at IS NULL",
        params![time, attempt],
    )?;
    // A missing wildcard is a diagnostic for this attempt, not a file in the final set.
    files(tx, submission, id, &end.files, requeue.is_some())?;
    if interrupted {
        crate::queue::timeline::interrupted(tx, attempt)?;
        return record(tx, id, "requeued", &format!("{id} will restart after the Cutoff job."));
    }
    if let Some(reason) = retry_error {
        let (used, limit): (u32, u32) = tx.query_row(
            "SELECT (SELECT count(*) FROM attempt WHERE job_id=j.id AND retry_error IS NOT NULL),retry_limit FROM job j WHERE id=?",
            [id], |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        return record(tx, id, "requeued", &format!("{id} queued retry {used}/{limit}. {reason}"));
    }
    if state == "failed" && !python {
        retry::machine_failure(tx, attempt, id)?;
    }
    let message = match error {
        Some(reason) => format!("{id} failed. {reason}"),
        None => format!("{id} ended. State: {state}."),
    };
    record(tx, id, "ended", &message)?;
    operations::ended(tx, id)
}

fn files(tx: &Transaction, submission: i64, id: &str, files: &[Artifact], requeued: bool) -> Result<()> {
    let mut write = tx.prepare_cached(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes,sha256,problem)
         VALUES (?,?,?,?,?,?,?,?)
         ON CONFLICT(submission_id,category,path) DO UPDATE SET state=excluded.state,bytes=excluded.bytes,
             sha256=excluded.sha256,problem=excluded.problem
         WHERE file.job_id=excluded.job_id",
    )?;
    for file in files {
        if requeued && file.sha256.is_none() {
            continue;
        }
        let state = match (&file.problem, &file.sha256) {
            (Some(_), None) => "missing",
            (Some(_), Some(_)) => "bad",
            _ => "ready",
        };
        let size = (state != "missing").then_some(i64::try_from(file.bytes)?);
        if write.execute(params![submission, file.category, file.path, id, state, size, file.sha256, file.problem])?
            == 0
        {
            return Err(format!("Another job owns {}.", file.path).into());
        }
    }
    Ok(())
}
