//! Checks use observed boundaries and samples. A warning belongs to one attempt, even after recovery.

use super::record;
use crate::shared::{Result, now};
use comsolq_engine::runs::logs::Progress;
use rusqlite::{Transaction, params};

pub(super) struct Checks<'a> {
    pub attempt: i64,
    pub job: &'a str,
}

impl Checks<'_> {
    /// Allocation failures can arrive before the next alert scan or while a run is frozen.
    pub fn notify_memory(&self, tx: &Transaction, text: &str) -> Result<()> {
        let message = format!("{} warning. {text}", self.job);
        tx.execute(
            "INSERT INTO message(submission_id,kind,text,created_at)
             SELECT submission_id,'warning',?,? FROM job WHERE id=?",
            params![message, now(), self.job],
        )?;
        record(tx, self.job, "warning", &message)
    }

    fn warn(&self, tx: &Transaction, code: &str, title: &str, advice: &str) -> Result<bool> {
        let new = tx.execute(
            "INSERT INTO warning(attempt_id,code,title,advice,raised_at) VALUES(?,?,?,?,?)
             ON CONFLICT(attempt_id,code) DO UPDATE SET title=excluded.title,advice=excluded.advice,
             raised_at=excluded.raised_at,cleared_at=NULL,told_at=NULL
             WHERE warning.code='memory' AND warning.cleared_at IS NOT NULL",
            params![self.attempt, code, title, advice, now()],
        )? > 0;
        if new {
            record(tx, self.job, "warning", &format!("{} {title} {advice}", self.job))?;
        }
        Ok(new)
    }

    pub fn log(&self, tx: &Transaction, p: &Progress, gpu: bool) -> Result<bool> {
        let mut raised = false;
        if p.iterations >= 15 {
            raised |= self.warn(
                tx,
                "converge",
                &format!("Hard to converge: one solve is at iteration {}.", p.iterations),
                "Check the log. Smaller load steps can help.",
            )?;
        }
        if gpu && p.done > 0 && !p.used_cudss {
            raised |= self.warn(
                tx,
                "gpu",
                "Booked the GPU but does not use it.",
                "Check that the script uses cuDSS when the GPU is on.",
            )?;
        }
        if p.on_disk {
            raised |= self.warn(
                tx,
                "disk",
                "Works on the disk.",
                "The solver switched to disk. A smaller model can run faster.",
            )?;
        }
        Ok(raised)
    }

    pub fn idle(&self, tx: &Transaction, quiet: bool) -> Result<bool> {
        if quiet {
            self.warn(
                tx,
                "quiet",
                "May be stuck: no log line and little processor use for 5 minutes.",
                "Check the log before stopping this run.",
            )
        } else {
            Ok(tx.execute(
                "UPDATE warning SET cleared_at=? WHERE attempt_id=? AND code='quiet' AND cleared_at IS NULL",
                params![now(), self.attempt],
            )? > 0)
        }
    }

    pub fn memory(&self, tx: &Transaction, used_mb: u64, booked: u32, at: i64) -> Result<bool> {
        let when = comsolq_shared::words::stamp(crate::shared::seconds(at));
        let limit = u64::from(booked) * 1024;
        self.warn(
            tx,
            "memory",
            &format!("{when} · RAM {used_mb} MiB exceeded the {limit} MiB booking by more than 1 GiB."),
            "Check the updated RAM booking and peak.",
        )
    }

    pub fn recovered(&self, tx: &Transaction, used_mb: u64, at: i64) -> Result<bool> {
        let cleared = tx.execute(
            "UPDATE warning SET cleared_at=max(raised_at,?1) WHERE attempt_id=?2 AND code='memory'
             AND cleared_at IS NULL AND ?3 <= (SELECT memory_mb FROM attempt WHERE id=?2)",
            params![at, self.attempt, i64::try_from(used_mb)?],
        )? > 0;
        if cleared {
            let when = comsolq_shared::words::stamp(crate::shared::seconds(at));
            record(
                tx,
                self.job,
                "memory",
                &format!("{} {when} · RAM recovered. {used_mb} MiB within booking.", self.job),
            )?;
        }
        Ok(cleared)
    }

    pub fn speed(&self, tx: &Transaction, elapsed: f64, usual: f64) -> Result<bool> {
        if usual <= 0. || elapsed < usual * 1.5 {
            return Ok(false);
        }
        self.warn(
            tx,
            "slow",
            &format!("A step takes {:.1} times as long as usual.", elapsed / usual),
            "Check other programs and the GPU in the run log.",
        )
    }
}
