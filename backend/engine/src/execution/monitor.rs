//! Only live observations go into the usage bars. A restart restores durable peaks,
//! then waits for a new sample from a verified worker before acting on current use.

use super::{Change, checks::Checks, record};
use crate::shared::{Result, now, seconds};
use comsolq_engine::runs::{logs::Progress, worker::Sample};
use rusqlite::{Connection, Row, Transaction, params};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(super) struct Monitor {
    pub id: String,
    pub machine: String,
    pub remote: bool,
    pub python: bool,
    pub unconfirmed: Option<String>,
    pub retry_at: Option<Instant>,
    pub retry_delay: Duration,
    pub sample_ms: Option<i64>,
    pub sample: Option<Sample>,
    pub gpu_before: Option<u64>,
    pub gpu_used: Option<u64>,
    pub first_over: bool,
    pub collecting: bool,
    pub protection_error: bool,
    pub pressure_stop: bool,
    pub cap: Option<u64>,
    pub freeze: Option<bool>,
    pub measured: Option<(u64, &'static str)>,
    pub frozen_at: Option<i64>,
    pub frozen_s: f64,
    pub request: u64,
    pub peak_ram: u64,
    pub peak_commit: u64,
    pub started: i64,
    pub starts: u32,
    lines: u64,
    unknowns: u64,
    idle_since: Option<Instant>,
    last_sample: Option<Instant>,
    previous_steps: f64,
    done: u32,
    usual: Option<f64>,
    warning: Option<String>,
    commit_alerted: bool,
}

impl Monitor {
    pub fn load(db: &Connection, row: &Row, attempt: i64, python: bool) -> Result<Self> {
        let mut monitor = Self {
            id: row.get("id")?,
            machine: row.get("machine_id")?,
            remote: row.get("remote")?,
            python,
            gpu_before: row.get::<_, Option<u32>>("gpu_before_mb")?.map(u64::from),
            first_over: row.get::<_, Option<i64>>("first_solve_mb")?.is_some(),
            collecting: matches!(row.get::<_, String>("stage")?.as_str(), "collect" | "check"),
            pressure_stop: row.get::<_, Option<String>>("pressure_stop")?.is_some(),
            frozen_at: row.get("frozen_at")?,
            frozen_s: row.get("frozen_s")?,
            request: row.get::<_, Option<i64>>("request_mb")?.unwrap_or(0) as u64,
            peak_ram: row.get::<_, Option<i64>>("peak_memory_mb")?.unwrap_or(0) as u64,
            peak_commit: row.get::<_, Option<i64>>("peak_reserved_mb")?.unwrap_or(0) as u64,
            started: row.get("started_at")?,
            starts: row.get("starts_here")?,
            done: row.get("steps_done")?,
            unknowns: row.get::<_, Option<i64>>("unknowns")?.unwrap_or(0) as u64,
            ..Self::default()
        };
        if !python {
            monitor.previous_steps =
                db.query_row("SELECT coalesce(sum(seconds),0.) FROM step WHERE attempt_id=?", [attempt], |r| r.get(0))?;
            monitor.usual = monitor.usual_step(db, attempt)?;
        }
        Ok(monitor)
    }

    /// Python has no first solve. Share spare memory from the first reading.
    pub fn share_memory(&self) -> bool {
        self.python || self.first_over
    }

    pub fn commit_warning(&self) -> Option<String> {
        let sample = self.sample.as_ref().filter(|s| s.near_commit_cap())?;
        Some(format!(
            "Windows Commit is near the job limit ({} of {} MiB). Free memory or reduce concurrent work.",
            sample.reserved_mb?, sample.cap_mb?
        ))
    }

    pub fn gpu(&self, current: Option<u64>) -> Option<u64> {
        current.zip(self.gpu_before).map(|(used, before)| used.saturating_sub(before))
    }

    pub fn fresh(&self) -> bool {
        self.sample_ms.map_or(!self.remote, |time| now().abs_diff(time) < 10_000)
    }

    pub fn elapsed(&self, time: i64) -> f64 {
        (seconds(self.frozen_at.unwrap_or(time) - self.started) - self.frozen_s).max(0.)
    }

    fn usual_step(&self, db: &Connection, attempt: i64) -> Result<Option<f64>> {
        Ok(db.query_row(
            "SELECT max(s.seconds) FROM job j JOIN attempt a ON a.job_id=j.id JOIN step s ON s.attempt_id=a.id
             WHERE j.state='done' AND j.setup=(SELECT setup FROM job WHERE id=?)
             AND a.gpu=(SELECT gpu FROM attempt WHERE id=?) AND a.requeued_why IS NULL AND a.purpose='solve'
             AND s.number=? AND s.seconds>0",
            params![self.id, attempt, self.done + 1],
            |r| r.get(0),
        )?)
    }

    pub fn progress(&mut self, db: &Transaction, attempt: i64, p: &Progress) -> Result<bool> {
        if self.lines != p.lines {
            self.lines = p.lines;
            self.idle_since = None;
        }
        self.peak_ram = self.peak_ram.max(p.peak_memory_mb);
        self.peak_commit = self.peak_commit.max(p.peak_reserved_mb);
        self.collecting |= p.all_done || p.error.is_some();
        if self.python {
            return Ok(false);
        }
        if let Some(size) = p.unknowns.filter(|u| *u > self.unknowns) {
            self.unknowns = size;
            self.first_over = false;
        }
        if p.first_solve_over && !self.first_over {
            self.first_over = true;
            let ram = self.peak_ram;
            if ram > 0 {
                self.measured = Some((ram, "the first solve"));
                db.execute(
                    "UPDATE attempt SET first_solve_mb=? WHERE id=? AND ended_at IS NULL",
                    params![i64::try_from(ram)?, attempt],
                )?;
            }
        }
        let mut alert = false;
        if p.done > self.done {
            let elapsed = db.query_row(
                "SELECT seconds FROM step WHERE attempt_id=? AND number=?",
                params![attempt, p.done],
                |r| r.get::<_, f64>(0),
            )?;
            if self.done + 1 == p.done
                && let Some(usual) = self.usual
            {
                alert = Checks { attempt, job: &self.id }.speed(db, elapsed, usual)?;
            }
            self.previous_steps += elapsed;
            self.done = p.done;
            self.usual = self.usual_step(db, attempt)?;
        }
        Ok(alert)
    }

    #[cfg(test)]
    pub fn usage(
        &mut self,
        db: &mut Connection,
        attempt: i64,
        sample: &Sample,
        gpu: Option<u64>,
        at: Instant,
    ) -> Result<Change> {
        let tx = db.transaction()?;
        let change = self.read_usage(&tx, attempt, sample, gpu, at, now())?;
        tx.commit()?;
        Ok(change)
    }

    pub fn read_usage(
        &mut self,
        tx: &Transaction,
        attempt: i64,
        sample: &Sample,
        gpu: Option<u64>,
        at: Instant,
        time: i64,
    ) -> Result<Change> {
        let check = Checks { attempt, job: &self.id };
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM attempt WHERE id=? AND ended_at IS NULL)", [attempt], |r| {
            r.get::<_, bool>(0)
        })? {
            return Ok(Change::None);
        }
        let was_near = self.sample.as_ref().is_some_and(Sample::near_commit_cap);
        if sample.unavailable {
            self.sample = None;
            self.sample_ms = None;
            if let Some(warning) = &sample.warning
                && self.warning.as_ref() != Some(warning)
            {
                record(tx, &self.id, "warning", &format!("{} {warning}", self.id))?;
            }
            self.warning.clone_from(&sample.warning);
            return Ok(if was_near { Change::Stage } else { Change::Usage });
        }
        let measured = sample.request_mb.filter(|n| *n > self.request);
        let ram = measured.map(|_| sample.memory_mb).filter(|n| *n > 0);
        let frozen = self.frozen_at.is_some();
        let change = sample.frozen != frozen;
        let fresh = self.last_sample.is_some_and(|prev| at.duration_since(prev) < Duration::from_secs(10));
        let idle = !sample.frozen && !self.collecting && sample.warning.is_none() && sample.cores < 0.2;
        let since = idle.then(|| self.idle_since.filter(|_| fresh).unwrap_or(at));
        let quiet = since.is_some_and(|t| at.duration_since(t) >= Duration::from_secs(300));
        let mut alert = check.idle(tx, quiet)?;
        alert |= check.recovered(tx, sample.memory_mb, time)?;
        if !self.collecting
            && !sample.frozen
            && let Some(usual) = self.usual
        {
            alert |= check.speed(tx, self.elapsed(time) - self.previous_steps, usual)?;
        }
        if let Some(warning) = &sample.warning
            && self.warning.as_ref() != Some(warning)
        {
            record(tx, &self.id, "warning", &format!("{} {warning}", self.id))?;
        }
        if change {
            let text = if sample.frozen {
                "Paused to protect memory."
            } else if sample.near_commit_cap() {
                "Run resumed alone. Commit is still near its cap."
            } else {
                "Memory pressure recovered. Run resumed."
            };
            let when = comsolq_shared::words::stamp(seconds(time));
            record(tx, &self.id, "memory", &format!("{} {when} · {text}", self.id))?;
        }
        tx.execute(
            "UPDATE attempt SET peak_memory_mb=nullif(max(coalesce(peak_memory_mb,0),?1),0),
             peak_reserved_mb=nullif(max(coalesce(peak_reserved_mb,0),coalesce(?2,0)),0),
             peak_gpu_memory_mb=nullif(max(coalesce(peak_gpu_memory_mb,0),coalesce(?3,0)),0),
             commit_cap_mb=?4,
             request_mb=coalesce(?5,request_mb), request_ram_mb=coalesce(?6,request_ram_mb),
             frozen_at=CASE WHEN ?7 THEN coalesce(frozen_at,?8) END,
             frozen_s=frozen_s+CASE WHEN ?7 THEN 0 ELSE max(0,?8-coalesce(frozen_at,?8))/1000. END
             WHERE id=?9 AND ended_at IS NULL",
            params![
                i64::try_from(sample.memory_mb)?,
                sample.reserved_mb.map(i64::try_from).transpose()?,
                gpu.map(i64::try_from).transpose()?,
                sample.cap_mb.map(i64::try_from).transpose()?,
                measured.map(i64::try_from).transpose()?,
                ram.map(i64::try_from).transpose()?,
                sample.frozen,
                time,
                attempt
            ],
        )?;
        self.sample_ms = Some(time);
        self.peak_ram = self.peak_ram.max(sample.memory_mb);
        self.peak_commit = self.peak_commit.max(sample.reserved_mb.unwrap_or(0));
        self.gpu_used = gpu;
        if let Some(n) = measured {
            self.request = n;
        }
        if change {
            if sample.frozen {
                self.frozen_at = Some(time);
            } else if let Some(t) = self.frozen_at.take() {
                self.frozen_s += seconds((time - t).max(0));
            }
        }
        if let Some(message) = &sample.warning {
            self.protection_error = ["Cannot freeze the run.", "Cannot resume the run.", "Cannot set the Commit cap"]
                .iter()
                .any(|prefix| message.starts_with(prefix));
        }
        self.warning.clone_from(&sample.warning);
        self.idle_since = since;
        self.last_sample = Some(at);
        self.sample = Some(sample.clone());
        if was_near != sample.near_commit_cap() {
            alert = true;
            if !self.commit_alerted
                && let Some(text) = self.commit_warning()
            {
                check.notify_memory(tx, &text)?;
                self.commit_alerted = true;
            }
        }
        Ok(if alert || measured.is_some() { Change::Stage } else { Change::Usage })
    }
}
