//! Snapshots and compiles run outside the database thread.

use crate::shared::Result;
use crate::shared::doors::Order;
use crate::shared::preparation::PreparationQueue;
use crate::{execution, files, operations, settings, submission};
use comsolq_shared::{Answer, work};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

pub(super) struct Submission {
    pub who: String,
    pub command: Option<String>,
    pub request: Box<work::Request>,
    pub answer: Sender<Answer>,
}

pub(super) enum Prepared {
    Submission(Box<submission::Prepared>),
    Files(Box<files::Prepared>),
    Machine(Box<settings::Prepared>),
}

pub(super) enum Finished {
    Prepared(Submission, std::result::Result<Prepared, String>),
    Run(i64),
    Wake(bool),
    Size(Box<super::sizing::Outcome>),
    Manifest(execution::manifest::Saved),
}

pub(super) struct Pool {
    tasks: PreparationQueue,
    runs: Arc<Mutex<HashMap<i64, VecDeque<execution::Notice>>>>,
    orders: Sender<Order<Finished>>,
}

impl Pool {
    pub fn new(orders: Sender<Order<Finished>>) -> Self {
        Self { tasks: PreparationQueue::new(), runs: Default::default(), orders }
    }

    pub fn prepare(
        &self,
        submission: Submission,
        task: impl FnOnce() -> Result<Prepared> + Send + 'static,
    ) -> Result<()> {
        let orders = self.orders.clone();
        self.schedule(move || {
            let result = task().map_err(|error| error.to_string());
            let _ = orders.send(Order::Finished(Box::new(Finished::Prepared(submission, result))));
        })
    }

    pub fn receiver(&self) -> impl Fn(execution::Notice) -> bool + Clone + Send + 'static {
        let orders = self.orders.clone();
        let runs = Arc::downgrade(&self.runs);
        move |notice| {
            let id = notice.attempt;
            let Some(runs) = runs.upgrade() else { return false };
            let mut runs = runs.lock().unwrap();
            let queue = runs.entry(id).or_default();
            queue.push_back(notice);
            queue.len() > 1 || orders.send(Order::Finished(Box::new(Finished::Run(id)))).is_ok()
        }
    }

    // One turn per attempt. A busy local worker cannot put its entire backlog ahead
    // of a helper that must wait for each database commit before sending another event.
    pub(super) fn take_run(&self, id: i64) -> execution::Notice {
        let mut runs = self.runs.lock().unwrap();
        let queue = runs.get_mut(&id).expect("a ready attempt has a queue");
        let notice = queue.pop_front().expect("a ready attempt has an event");
        if queue.is_empty() {
            runs.remove(&id);
        } else {
            self.orders.send(Order::Finished(Box::new(Finished::Run(id)))).expect("engine owns the inbox");
        }
        notice
    }

    pub(super) fn sized(&self) -> impl FnOnce(super::sizing::Outcome) + Send + 'static {
        let orders = self.orders.clone();
        move |result| {
            let _ = orders.send(Order::Finished(Box::new(Finished::Size(Box::new(result)))));
        }
    }

    pub fn wake(&self, wake: operations::Wake) -> Result<()> {
        let orders = self.orders.clone();
        // Only one sender can be active. It never occupies a submission worker.
        thread::Builder::new().spawn(move || {
            let _ = orders.send(Order::Finished(Box::new(Finished::Wake(wake.send()))));
        })?;
        Ok(())
    }

    pub fn write(&self, snapshot: execution::manifest::Snapshot) -> Result<()> {
        let orders = self.orders.clone();
        self.schedule(move || {
            let _ = orders.send(Order::Finished(Box::new(Finished::Manifest(snapshot.save()))));
        })
    }

    pub(super) fn schedule(&self, task: impl FnOnce() + Send + 'static) -> Result<()> {
        self.tasks.schedule(task)
    }
}
