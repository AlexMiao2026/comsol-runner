//! The actor owns attempts. Each worker owns one child and sends observations back to the actor.

mod checks;
mod cutoff;
mod events;
mod launch;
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
use comsolq_engine::runs::worker::remote::{Link, run as follow};
use comsolq_engine::runs::worker::{self, Control, End, Event};
use comsolq_engine::schedule::{Inputs, Start};
use comsolq_shared::State;
use rusqlite::{Connection, Transaction, params};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::thread;

pub(crate) fn record(tx: &Transaction, id: &str, kind: &str, message: &str) -> Result<()> {
    let by = history::By { who: "engine", command: None };
    let event = history::record(tx, by, kind, message, None)?;
    tx.execute("INSERT INTO event_job VALUES (?,?)", params![event, id])?;
    Ok(())
}

#[derive(Default)]
pub struct Workers {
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
        // A disconnected worker has already sent its end, possibly still waiting in the inbox.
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
    cursor: Option<remote::Cursor>,
}

impl Notice {
    fn local(attempt: i64, update: Update) -> Self {
        Self { attempt, update, cursor: None }
    }

    pub fn needs_retry(&self) -> bool {
        self.cursor.is_some() || matches!(self.update, Update::End(_))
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
        active.signal(spec.keep_model, stop.or_else(|| active.monitor.pressure_stop.then_some(true)));
        self.active.insert(attempt, active);
        let post = send.clone();
        let result = thread::Builder::new().name(spec.id.clone()).spawn(move || {
            let run = || match link {
                Some(link) => {
                    let group = spec.group.clone();
                    follow(
                        &link,
                        spec,
                        receive,
                        heard,
                        |error| post(Notice::local(attempt, Update::DeliveryBlocked(error))),
                        |record| remote::ingest(attempt, &group, record, &post),
                    )
                    .map(|()| None)
                }
                None => {
                    worker::run(spec, receive, |event| post(Notice::local(attempt, Update::Event(event)))).map(Some)
                }
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or_else(|_| Err("The worker stopped unexpectedly. Check the run folder.".into()));
            let end = match result {
                Ok(None) => return,
                Ok(Some(end)) => end,
                Err(error) => End { error: Some(error), ..End::default() },
            };
            post(Notice::local(attempt, Update::End(end)));
        });
        if let Err(e) = result {
            let end = End { error: Some(format!("Cannot start a worker. {e}")), ..End::default() };
            send(Notice::local(attempt, Update::End(end)));
        }
    }

    pub fn signal(&mut self, db: &Connection) -> Result<()> {
        if self.active.is_empty() {
            return Ok(());
        }
        let mut query = db.prepare_cached(
            "SELECT a.id,j.keep_model,CASE WHEN j.state='stopping' THEN i.force_stop OR a.cutoff_id IS NOT NULL END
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

    pub fn update(&mut self, db: &mut Connection, notice: &Notice) -> Result<Change> {
        let Some(active) = self.active.get_mut(&notice.attempt) else {
            return Ok(Change::None);
        };
        let attempt = notice.attempt;
        let tx = db.transaction()?;
        let time = if let Some(cursor) = &notice.cursor {
            if !active.monitor.remote || !cursor.advance(&tx, attempt)? {
                return Ok(Change::None);
            }
            cursor.time.max(active.monitor.started)
        } else {
            now()
        };
        // Keep the in-memory readings at the same boundary as the durable cursor on a failed write.
        let mut monitor = active.monitor.clone();
        let change = if let Update::Event(Event::Usage(sample)) = &notice.update {
            let current = if monitor.remote {
                self.samples.get(&monitor.machine).and_then(|s| s.gpu_used_mb)
            } else {
                self.gpu_now
            };
            let gpu = sample.gpu_mb.or_else(|| monitor.gpu(current));
            monitor.read_usage(&tx, attempt, sample, gpu, std::time::Instant::now(), time)?
        } else {
            let mut change = events::apply(&tx, attempt, &notice.update, time, notice.cursor.is_some())?;
            if !matches!(change, Change::None) {
                match &notice.update {
                    Update::Event(Event::Progress { progress, .. }) => {
                        if monitor.progress(&tx, attempt, progress)? {
                            change = Change::Stage;
                        }
                    }
                    Update::Event(Event::Collecting) => monitor.collecting = true,
                    _ => {}
                }
            }
            change
        };
        tx.commit()?;
        active.monitor = monitor;
        if let Some(cursor) = &notice.cursor {
            let _ = cursor.saved.send(true);
        }
        if matches!(notice.update, Update::End(_)) {
            self.active.remove(&attempt);
            self.receipts.reload |= notice.cursor.is_some();
        }
        Ok(change)
    }
}

#[cfg(test)]
mod tests;
