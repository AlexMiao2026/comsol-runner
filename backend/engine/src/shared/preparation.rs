//! Limit concurrent checks and transfers while allowing bursts of submissions.

use super::Result;
use comsolq_shared::work::Action;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

const WORKERS: usize = 2;
const CAPACITY: usize = 128;
const FULL: &str = "Too many pending checks or transfers. Try again shortly.";
type Task = Box<dyn FnOnce() + Send>;

pub fn needed(action: &Action) -> bool {
    matches!(
        action,
        Action::Submit(_)
            | Action::Again { .. }
            | Action::Measure(_)
            | Action::Fetch { .. }
            | Action::Clean { .. }
            | Action::Machine(_)
    )
}

/// Bound file copies that start on connection threads before their requests enter the queue.
#[derive(Default)]
pub struct Snapshots {
    active: AtomicUsize,
}

#[must_use = "Keep the reservation until the request has been answered"]
#[derive(Debug)]
pub struct Reservation<'a>(&'a AtomicUsize);

impl Snapshots {
    pub fn reserve(&self) -> Result<Reservation<'_>> {
        // The count limits copies only. No file data is shared through it.
        self.active
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < WORKERS + CAPACITY).then_some(n + 1))
            .map_err(|_| FULL)?;
        Ok(Reservation(&self.active))
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct PreparationQueue {
    tasks: mpsc::SyncSender<Task>,
}

impl PreparationQueue {
    pub fn new() -> Self {
        // The database thread must still take pause, status and completion messages during a burst.
        let (tasks, queue) = mpsc::sync_channel::<Task>(CAPACITY);
        let queue = Arc::new(Mutex::new(queue));
        for _ in 0..WORKERS {
            let queue = Arc::clone(&queue);
            thread::spawn(move || {
                // Drop the lock before working so the other worker can take the next task.
                let next = || queue.lock().unwrap().recv();
                while let Ok(task) = next() {
                    task();
                }
            });
        }
        Self { tasks }
    }

    pub fn schedule(&self, task: impl FnOnce() + Send + 'static) -> Result<()> {
        self.tasks.try_send(Box::new(task)).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => FULL.into(),
            mpsc::TrySendError::Disconnected(_) => "The workers that check submissions have stopped.".into(),
        })
    }
}

#[test]
fn only_one_connection_can_take_the_last_snapshot_slot_and_it_is_reusable() {
    let snapshots = Snapshots::default();
    let _held: Vec<_> = (1..WORKERS + CAPACITY).map(|_| snapshots.reserve().unwrap()).collect();
    let ready = std::sync::Barrier::new(2);
    let reserve = || {
        ready.wait();
        snapshots.reserve().ok()
    };
    thread::scope(|scope| {
        let other = scope.spawn(reserve);
        let first = reserve();
        let second = other.join().unwrap();
        assert_ne!(first.is_some(), second.is_some());
        assert_eq!(snapshots.reserve().unwrap_err().to_string(), FULL);
    });
    let _next = snapshots.reserve().unwrap();
    assert_eq!(snapshots.reserve().unwrap_err().to_string(), FULL);
}
