//! The actor owns attempts. Each worker owns one child and sends observations back to the actor.

mod checks;
mod cutoff;
mod events;
mod launch;
pub(crate) mod live;
pub mod manifest;
mod monitor;
mod protection;
mod remote;
mod retry;

pub use cutoff::cutoff_holds;
pub use events::{Change, Update};
use launch::Run;
pub use launch::check_mode;
use monitor::Monitor;

use crate::shared::{Result, history, now};
#[cfg(test)]
use comsolq_engine::runs::worker::End;
use comsolq_engine::runs::worker::remote::{Link, run as follow};
use comsolq_engine::runs::worker::{self, Control, Event, RunError};
use comsolq_engine::schedule::{Inputs, Start};
use comsolq_shared::State;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) fn record(tx: &Transaction, id: &str, kind: &str, message: &str) -> Result<()> {
    let by = history::By { who: "engine", command: None };
    let numbered;
    let message = if let Some(experiment) = crate::experiments::read(tx, id, None)? {
        // A requeue has already cleared the active placement. Its event still belongs to the attempt that ended.
        let attempt = tx
            .prepare_cached(
                "SELECT number,machine_code FROM attempt WHERE job_id=? AND purpose='solve' ORDER BY number DESC LIMIT 1",
            )?
            .query_row([id], |row| Ok((row.get::<_, u32>(0)?, row.get(1)?)))
            .optional()?;
        let text = message.strip_prefix(id).and_then(|s| s.strip_prefix(' ')).unwrap_or(message);
        numbered = match attempt {
            Some((number, code)) => {
                format!("[{}] [{id}] [Attempt {number}] {text}", experiment.with_machine(code).display_id)
            }
            None => format!("[{}] [{id}] {text}", experiment.id),
        };
        &numbered
    } else {
        message
    };
    let event = history::record(tx, by, kind, message, None)?;
    tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, id])?;
    Ok(())
}

#[derive(Default)]
pub struct Workers {
    pub live: live::Readings,
    active: HashMap<i64, Active>,
    pub gpu_now: Option<u64>,
    budgets: HashMap<String, protection::Budget>,
    links: HashMap<String, Link>,
    samples: HashMap<String, crate::bridge::Sample>,
    receipts: remote::Receipts,
}

struct Active {
    monitor: Monitor,
    controls: Sender<Control>,
    keep: bool,
    stop: Option<bool>,
}

impl Active {
    fn signal(&mut self, keep: bool, stop: Option<bool>) {
        // The database keeps the latest requests even when a controller is detached.
        if self.keep != keep {
            let _ = self.controls.send(Control::Keep(keep));
            self.keep = keep;
        }
        if let Some(kill) = stop
            && self.stop != stop
        {
            if !kill {
                let _ = self.controls.send(Control::Freeze(false));
            }
            let _ = self.controls.send(if kill { Control::Kill } else { Control::Stop });
            self.stop = stop;
        }
    }
}

pub struct Notice {
    pub attempt: i64,
    pub update: Update,
    observed_at: i64,
    cursor: Option<remote::Cursor>,
}

impl Notice {
    pub(crate) fn local(attempt: i64, update: Update) -> Self {
        Self { attempt, update, observed_at: now(), cursor: None }
    }

    pub fn can_batch(&self) -> bool {
        match &self.update {
            Update::Event(Event::Progress { .. }) => true,
            Update::Event(Event::Usage(s)) => {
                !s.frozen
                    && s.warning.is_none()
                    && s.request_mb.is_none()
                    && s.cap_mb.is_none_or(|cap| s.memory_mb.max(s.reserved_mb.unwrap_or(0)) < cap - cap / 10)
            }
            _ => false,
        }
    }
}

impl Workers {
    pub fn set_links(&mut self, links: HashMap<String, Link>) {
        self.links = links;
    }

    pub fn set_samples(&mut self, samples: HashMap<String, crate::bridge::Sample>) {
        self.samples = samples;
    }

    pub fn acknowledge(&mut self, db: &Connection) -> Result<()> {
        self.receipts.send(db, &self.links)
    }

    pub fn recover(&mut self, db: &Connection, send: impl Fn(Notice) -> bool + Clone + Send + 'static) -> Result<()> {
        self.receipts.reload = true;
        for run in launch::recover(db)? {
            if self.active.contains_key(&run.attempt) {
                continue;
            }
            let link = if run.monitor.remote {
                let Some(link) = self.links.get(&run.monitor.machine) else { continue };
                Some(link.clone())
            } else {
                None
            };
            self.attach(run, link, send.clone());
        }
        Ok(())
    }

    /// A detached controller leaves its booking in place while the actor waits to rejoin it.
    pub fn reattach(&mut self, db: &Connection, send: impl Fn(Notice) -> bool + Clone + Send + 'static) -> Result<()> {
        let now = Instant::now();
        let due: Vec<_> = self
            .active
            .iter()
            .filter_map(|(&attempt, active)| active.monitor.retry_at.filter(|&at| at <= now).map(|_| attempt))
            .collect();
        for attempt in due {
            let mut run = launch::resume(db, attempt)?;
            let link = if run.monitor.remote {
                let Some(link) = self.links.get(&run.monitor.machine) else { continue };
                Some(link.clone())
            } else {
                None
            };
            let prior = &self.active[&attempt].monitor;
            run.monitor.unconfirmed.clone_from(&prior.unconfirmed);
            run.monitor.retry_delay = prior.retry_delay;
            run.monitor.cap = prior.cap;
            run.monitor.freeze = prior.freeze;
            self.attach(run, link, send.clone());
        }
        Ok(())
    }

    pub fn start(
        &mut self,
        db: &mut Connection,
        state: &State,
        inputs: &Inputs,
        start: &Start,
        send: impl Fn(Notice) -> bool + Clone + Send + 'static,
    ) -> Result<bool> {
        let Some(demand) = inputs.jobs.get(&start.id) else {
            return Ok(false);
        };
        let Some(job) = state.jobs.iter().find(|job| job.id == start.id) else {
            return Ok(false);
        };
        let Some(machine) = state.machines.iter().find(|m| m.id == start.machine) else { return Ok(false) };
        if !machine.closed(state.now).is_empty() || state.paused || job.paused || !job.is_waiting() {
            return Ok(false);
        }
        let usual = if start.gpu { demand.gpu.seconds } else { demand.cpu.seconds };
        let (link, gpu) = if machine.address.is_some() {
            let Some(link) = self.links.get(&machine.id) else { return Ok(false) };
            if !link.peer().is_some_and(|p| p.replay() == inputs.replay) {
                return Ok(false);
            }
            (Some(link.clone()), self.samples.get(&machine.id).and_then(|s| s.gpu_used_mb))
        } else {
            (None, self.gpu_now)
        };
        let gpu_before = gpu.filter(|_| start.gpu);
        let Some(mut run) = launch::reserve(db, start, &job.why, usual, gpu_before, machine.address.as_deref())? else {
            return Ok(false);
        };
        run.monitor.cap = self.budgets.get(&machine.id).and_then(|b| b.start_cap(start.memory));
        self.attach(run, link, send);
        Ok(true)
    }

    fn attach(&mut self, run: Run, link: Option<Link>, send: impl Fn(Notice) -> bool + Clone + Send + 'static) {
        let Run { attempt, spec, stop, monitor, heard } = run;
        let (controls, receive) = mpsc::channel();
        let mut active = Active { controls, keep: spec.keep_model, stop: None, monitor };
        if let Some(mb) = active.monitor.cap {
            let _ = active.controls.send(Control::Cap(mb));
        }
        if let Some(freeze) = active.monitor.freeze {
            let _ = active.controls.send(Control::Freeze(freeze));
        }
        active.signal(spec.keep_model, stop.or_else(|| active.monitor.pressure_stop.then_some(true)));
        self.active.insert(attempt, active);
        let resume = spec.resume.is_some();
        let reading = self.live.register(&spec.id, self.active[&attempt].monitor.started);
        let logs = reading.logs();
        let sink = send.clone();
        let post = move |notice: Notice| {
            reading.observe(&notice.update, notice.observed_at);
            sink(notice)
        };
        let result = thread::Builder::new().name(spec.id.clone()).spawn(move || {
            let run = || match link {
                Some(link) => {
                    let group = spec.group.clone();
                    follow(
                        &link,
                        spec,
                        receive,
                        heard,
                        logs,
                        |issue| post(Notice::local(attempt, issue)),
                        |record, flush| remote::ingest(attempt, &group, record, flush, &post),
                    )
                    .map(|()| None)
                }
                None => worker::run_checked(spec, receive, |event| post(Notice::local(attempt, Update::Event(event))))
                    .map(Some),
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| {
                Err(RunError::Unconfirmed("The worker stopped unexpectedly. Check the run folder.".into()))
            });
            let result = match result {
                Ok(None) => return,
                Ok(Some(end)) => Ok(end),
                Err(error) => Err(error),
            };
            post(Notice::local(attempt, Update::outcome(result)));
        });
        if let Err(e) = result {
            let reason = format!("Cannot start a worker. {e}");
            let error = if resume { RunError::Unconfirmed(reason) } else { RunError::BeforeLaunch(reason) };
            send(Notice::local(attempt, Update::outcome(Err(error))));
        }
    }

    pub fn signal(&mut self, db: &Connection) -> Result<()> {
        if self.active.is_empty() {
            return Ok(());
        }
        let mut query = db.prepare_cached(
            "SELECT a.id,j.python IS NULL AND j.keep_model,
                    CASE WHEN j.state='stopping' THEN i.force_stop OR a.cutoff_id IS NOT NULL END
             FROM attempt a JOIN job j ON j.id=a.job_id JOIN job_input i ON i.job_id=j.id
             WHERE a.ended_at IS NULL",
        )?;
        let mut rows = query.query([])?;
        while let Some(r) = rows.next()? {
            if let Some(active) = self.active.get_mut(&r.get::<_, i64>(0)?) {
                active.signal(r.get(1)?, r.get(2)?);
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn update(&mut self, db: &mut Connection, notice: &Notice) -> Result<Change> {
        Ok(self.persist(db, std::slice::from_ref(notice))?.pop().unwrap_or(Change::None))
    }

    pub fn persist(&mut self, db: &mut Connection, batch: &[Notice]) -> Result<Vec<Change>> {
        let attempt = batch[0].attempt;
        let Some(active) = self.active.get_mut(&attempt) else { return Ok(vec![]) };
        let mut monitor = active.monitor.clone();
        let current =
            if monitor.remote { self.samples.get(&monitor.machine).and_then(|s| s.gpu_used_mb) } else { self.gpu_now };
        let mut changes = Vec::with_capacity(batch.len());
        let tx = db.transaction()?;
        for notice in batch {
            if notice.attempt != attempt {
                return Err("Cannot mix attempts in a worker batch.".into());
            }
            if let Some(cursor) = &notice.cursor {
                if !monitor.remote {
                    return Ok(vec![]);
                }
                match cursor.advance(&tx, attempt)? {
                    remote::Advance::Stale => return Ok(vec![]),
                    remote::Advance::Repeated => continue,
                    remote::Advance::Next => {}
                }
            }
            let change = notice.apply(&tx, &mut monitor, active.stop.is_some(), current)?;
            changes.push(change);
        }
        tx.commit()?;
        active.monitor = monitor;
        for notice in batch {
            if let Some(cursor) = &notice.cursor {
                cursor.confirm();
            }
        }
        if matches!(changes.last(), Some(Change::Ended)) {
            self.live.remove(&active.monitor.id);
            self.active.remove(&attempt);
            self.receipts.reload |= batch[0].cursor.is_some();
        }
        Ok(changes)
    }
}

impl Notice {
    fn apply(&self, tx: &Transaction, monitor: &mut Monitor, stopping: bool, current: Option<u64>) -> Result<Change> {
        let attempt = self.attempt;
        let time = self.observed_at.max(monitor.started);
        let mut change = if let Update::Unconfirmed { reason, detached } = &self.update {
            if *detached {
                monitor.retry_delay = (monitor.retry_delay * 2).clamp(Duration::from_secs(1), Duration::from_secs(60));
                monitor.retry_at = Some(Instant::now() + monitor.retry_delay);
                monitor.sample = None;
                monitor.sample_ms = None;
            }
            if monitor.unconfirmed.as_ref() == Some(reason) {
                Change::None
            } else {
                monitor.unconfirmed = Some(reason.clone());
                events::apply(tx, attempt, &self.update, time, false)?
            }
        } else if let Update::Event(Event::Usage(sample)) = &self.update {
            let gpu = sample.gpu_mb.or_else(|| monitor.gpu(current));
            monitor.read_usage(tx, attempt, sample, gpu, Instant::now(), time)?
        } else {
            let mut change = events::apply(tx, attempt, &self.update, time, self.cursor.is_some())?;
            if !matches!(change, Change::None) {
                match &self.update {
                    Update::Event(Event::Progress { progress, .. }) => {
                        if monitor.progress(tx, attempt, progress)? {
                            change = Change::Stage;
                        }
                    }
                    Update::Event(Event::Collecting) => monitor.collecting = true,
                    _ => {}
                }
            }
            change
        };
        // A rejoined worker reports its identity and usage before attempting a pending stop.
        if matches!(self.update, Update::Event(_)) && !stopping && !monitor.pressure_stop {
            monitor.retry_delay = Duration::ZERO;
            if monitor.unconfirmed.take().is_some() {
                change = Change::Stage;
            }
        }
        Ok(change)
    }
}

#[cfg(test)]
mod tests;
