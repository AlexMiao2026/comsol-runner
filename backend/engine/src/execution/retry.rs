//! A memory stop is a request until the verified worker confirms the end.
//! A stop from the owner always wins, even when both requests were in flight.

use super::record;
use crate::operations::MemoryError;
use crate::shared::Result;
use comsolq_engine::{memory, runs::logs::memory_failure, runs::worker::End};
use rusqlite::{Transaction, params};

pub(super) enum Outcome {
    Stopped,
    Failed(String),
    Memory(MemoryError),
    Retry(&'static str),
    RetryCommit { peak_mb: u32, cap_mb: Option<u32> },
    Interrupted,
    Done,
}

pub(super) fn outcome(tx: &Transaction, attempt: i64, end: &End, python: bool) -> Result<Outcome> {
    let mut statement = tx.prepare_cached(
        "SELECT j.state,j.latest,j.asked_gpu,a.gpu,a.memory_mb,a.commit_cap_mb,
                (SELECT max(memory_limit_mb) FROM machine m WHERE m.removed_at IS NULL
                   AND (m.id=a.machine_id OR (
                        j.asked_machine IS NULL AND (j.asked_gpu IS NOT 1 OR (m.gpu_allowed AND m.gpu_name IS NOT NULL))
                        AND (m.address IS NULL OR EXISTS (SELECT 1 FROM setting WHERE name='helper:'||m.id))))),
                c.pressure_stop,a.peak_reserved_mb,
                (SELECT count(*) FROM attempt b WHERE b.job_id=a.job_id AND b.machine_id=a.machine_id
                  AND b.purpose='solve' AND b.cutoff_id IS NULL),
                EXISTS (SELECT 1 FROM attempt b WHERE b.job_id=a.job_id AND b.requeued_why='out of memory'),
                a.cutoff_id IS NOT NULL AND NOT EXISTS (
                    SELECT 1 FROM job_input WHERE job_id=a.job_id AND force_stop=1) AS retry_cutoff
         FROM attempt a JOIN run_control c ON c.attempt_id=a.id JOIN job j ON j.id=a.job_id
         WHERE a.id=?",
    )?;
    let mut rows = statement.query([attempt])?;
    let r = rows.next()?.ok_or("Missing run.")?;
    if !r.get::<_, bool>(1)? {
        return Ok(Outcome::Stopped);
    }
    if r.get::<_, String>(0)? == "stopping" {
        if !r.get::<_, bool>("retry_cutoff")? {
            return Ok(Outcome::Stopped);
        }
        // The worker may already have finished before the signal arrived. Never repeat a successful solve.
        if end.stopped {
            return Ok(Outcome::Interrupted);
        }
        return Ok(match end.error.as_ref().or_else(|| end.files.iter().find_map(|f| f.problem.as_ref())) {
            Some(error) => Outcome::Failed(error.clone()),
            None => Outcome::Done,
        });
    }
    let starts = r.get::<_, u32>(9)?;
    if let Some(why) = r.get::<_, Option<String>>(7)? {
        if let Ok(failure) = serde_json::from_str(&why) {
            return Ok(Outcome::Memory(failure));
        }
        if why.starts_with("Too large") || starts >= 3 {
            return Ok(Outcome::Failed(why));
        }
        // A worker error, such as an identity mismatch, cannot confirm the process stopped.
        if end.stopped {
            return Ok(Outcome::Retry("no room"));
        }
    }
    if end.stopped {
        return Ok(Outcome::Stopped);
    }
    let Some(error) = end.error.as_deref().or_else(|| end.files.iter().find_map(|f| f.problem.as_deref())) else {
        return Ok(Outcome::Done);
    };
    match memory_failure(error) {
        Some(true) if starts < 3 && r.get::<_, bool>(3)? && r.get::<_, Option<bool>>(2)?.is_none() => {
            Ok(Outcome::Retry("GPU memory"))
        }
        Some(false) => {
            let booked = r.get::<_, u32>(4)?.div_ceil(1024);
            let limit = r.get::<_, u32>(6)?.div_ceil(1024);
            let cap_mb = r.get::<_, Option<u32>>(5)?;
            let peak = r.get::<_, Option<u32>>(8)?;
            // A large allocation may fail between samples. The last cap and lifetime peak need not coincide.
            if python && let Some(peak_mb) = peak.filter(|&mb| mb > 0) {
                if starts < 3 && !r.get::<_, bool>(10)? {
                    let floor = memory::commit_with_margin(u64::from(peak_mb.max(r.get::<_, u32>(4)?)));
                    tx.execute(
                        "UPDATE attempt SET commit_retry_mb=? WHERE id=?",
                        params![i64::try_from(floor)?, attempt],
                    )?;
                    return Ok(Outcome::RetryCommit { peak_mb, cap_mb });
                }
                return Ok(Outcome::Memory(MemoryError::Allocation { peak_mb, cap_mb }));
            }
            if let Some((cap, peak)) = cap_mb.zip(peak)
                && peak >= cap
            {
                // A refused Commit allocation says nothing about the physical limit.
                tx.execute("UPDATE attempt SET refused_mb=?,commit_retry_mb=? WHERE id=?", params![cap, cap, attempt])?;
                if starts < 3 {
                    return Ok(Outcome::Retry("no room"));
                }
                return Ok(Outcome::Memory(MemoryError::Refused { cap_mb: cap }));
            }
            if starts < 3 && memory::after_out_of_memory(booked, r.get(10)?).is_some_and(|n| n <= limit) {
                return Ok(Outcome::Retry("out of memory"));
            }
            Ok(Outcome::Failed(if python {
                error.into()
            } else {
                format!("{error} Try a coarser mesh, symmetry or an iterative solver.")
            }))
        }
        _ => Ok(Outcome::Failed(error.into())),
    }
}

pub(super) fn machine_failure(tx: &Transaction, attempt: i64, job: &str) -> Result<()> {
    // Python failures say nothing about COMSOL. An owner resume starts a new streak.
    let streak: bool = tx.query_row(
        "WITH last AS (
            SELECT j.script,j.state,a.id FROM attempt a JOIN job j ON a.job_id=j.id
            WHERE j.python IS NULL AND a.machine_id=(SELECT machine_id FROM attempt WHERE id=?)
              AND a.ended_at IS NOT NULL AND a.purpose='solve' AND a.requeued_why IS NULL
              AND a.id>coalesce((SELECT cast(value AS INTEGER) FROM setting WHERE name='resumed:'||a.machine_id),0)
            ORDER BY a.ended_at DESC,a.id DESC LIMIT 3
        ) SELECT count(DISTINCT script)=3 AND min(state='failed') FROM last",
        [attempt],
        |r| r.get(0),
    )?;
    if streak
        && tx.execute(
            "UPDATE machine SET paused_by='engine' WHERE id=(SELECT machine_id FROM attempt WHERE id=?)
         AND paused_by IS NULL",
            [attempt],
        )? > 0
    {
        record(
            tx,
            job,
            "machine",
            "Three different scripts in a row failed on this computer. It takes no new jobs. Check COMSOL before resuming it.",
        )?;
    }
    Ok(())
}
