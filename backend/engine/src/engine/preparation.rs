//! Snapshots and compiles run outside the database thread.

use crate::shared::Result;
use crate::shared::doors::Order;
use crate::shared::preparation::PreparationQueue;
use crate::{execution, files, operations, settings, submission};
use comsolq_shared::{Answer, work};
use std::sync::mpsc::Sender;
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
    Run(execution::Notice),
    Wake(bool),
    Size(Box<super::sizing::Outcome>),
    Manifest(execution::manifest::Saved),
}

pub(super) struct Pool {
    tasks: PreparationQueue,
    orders: Sender<Order<Finished>>,
}

impl Pool {
    pub fn new(orders: Sender<Order<Finished>>) -> Self {
        Self { tasks: PreparationQueue::new(), orders }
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
        move |notice| orders.send(Order::Finished(Box::new(Finished::Run(notice)))).is_ok()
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
