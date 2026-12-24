//! Each queue worker follows its machine's connection. Losing a connection
//! never concludes an attempt and never assigns it a new launch key.
use super::{Batch, Control, End, Order, Prepared, Read, Record, Spec, Update, files, token};
use crate::relay::{Error, Peer};
use crate::runs::transfer;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(45);
const INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Default)]
pub struct Link(Arc<(Mutex<Option<Peer>>, Condvar)>);

impl Link {
    pub fn set(&self, peer: Option<Peer>) {
        *self.0.0.lock().unwrap() = peer;
        self.0.1.notify_all();
    }

    pub fn peer(&self) -> Option<Peer> {
        self.0.0.lock().unwrap().clone().filter(Peer::alive)
    }

    fn wait(&self) -> Option<Peer> {
        let (lock, change) = &*self.0;
        let (peer, _) = change
            .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(1), |p| !p.as_ref().is_some_and(Peer::alive))
            .unwrap();
        peer.clone().filter(Peer::alive)
    }
}

enum Failure {
    Retry,
    Blocked(String),
    Stop(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Closed | Error::Timeout | Error::Busy => Self::Retry,
            _ => Self::Stop(error.to_string()),
        }
    }
}

fn call<T: DeserializeOwned>(peer: &Peer, method: &str, body: Value) -> Result<T, Failure> {
    let value = peer.call_checked(method, body, TIMEOUT)?;
    serde_json::from_value(value).map_err(|e| Failure::Stop(e.to_string()))
}

fn transfer_error(peer: &Peer, message: String) -> Failure {
    if !peer.alive() || message == Error::Timeout.to_string() || message == Error::Busy.to_string() {
        Failure::Retry
    } else {
        Failure::Stop(message)
    }
}

struct Follow<'a> {
    spec: &'a Spec,
    order: Order,
    controls: Receiver<Control>,
    pending: Vec<Control>,
    after: u64,
    serial: u64,
    finished: bool,
}

impl Follow<'_> {
    fn queue(&mut self, control: Control) {
        // Keep just the latest value for each control during an outage.
        self.pending.retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&control));
        self.pending.push(control);
    }

    fn receive(&mut self) -> bool {
        loop {
            match self.controls.try_recv() {
                Ok(control) => self.queue(control),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn wait(&mut self, delay: Duration) -> bool {
        let start = Instant::now();
        loop {
            match self.controls.recv_timeout(delay.saturating_sub(start.elapsed())) {
                // Controls cannot change a finished run or shorten the delay between downloads.
                Ok(_) if self.finished && start.elapsed() < delay => continue,
                Ok(control) => self.queue(control),
                Err(RecvTimeoutError::Disconnected) => return false,
                Err(RecvTimeoutError::Timeout) => {}
            }
            return true;
        }
    }

    fn deliver(&self, peer: &Peer, download: Option<&str>, end: &mut End) -> Result<(), Failure> {
        use transfer::PullError;
        let list = files::outputs(self.spec, end).map_err(|e| Failure::Stop(e.to_string()))?;
        if list.is_empty() {
            return Ok(());
        }
        let download = download.ok_or_else(|| Failure::Stop("Missing files.".into()))?;
        let stage = self.spec.category("other").join(format!(".download-{}", self.order.key));
        let blocked = |error: std::io::Error| Failure::Blocked(error.to_string());
        if !stage.try_exists().map_err(blocked)? {
            transfer::pull_checked(peer, download, &stage, &list).map_err(|error| match error {
                PullError::Invalid(message) => Failure::Stop(message),
                PullError::Relay(error) => error.into(),
                PullError::Local(error) => blocked(error),
            })?;
        }
        files::install(self.spec, &stage, &list, end).map_err(blocked)
    }

    fn session(&mut self, peer: &Peer, send: &mut impl FnMut(Record) -> bool) -> Result<(), Failure> {
        if peer.replay() != self.order.replay {
            return Err(Failure::Stop(Error::Replay.to_string()));
        }
        let identity = self.spec.resume.filter(|id| *id != (0, 0));
        let known = self.after > 0 || self.finished;
        let prepared: Prepared = call(peer, "worker.prepare", json!([self.order, known, identity]))?;
        if let Some(upload) = prepared.upload {
            transfer::push(peer, &upload, &self.spec.folder, &self.order.inputs)
                .map_err(|e| transfer_error(peer, e))?;
        }
        // A timed-out command may still be in flight on the old bridge.
        self.serial = self.serial.max(prepared.serial);
        while self.receive() {
            if !self.pending.is_empty() {
                self.serial = self.serial.checked_add(1).ok_or_else(|| Failure::Stop("Too many controls.".into()))?;
            }
            let request = Read {
                key: self.order.key.clone(),
                after: self.after,
                serial: self.serial,
                controls: self.pending.clone(),
            };
            let reply: Batch = call(peer, "worker.read", json!(request))?;
            self.pending.clear();
            let empty = reply.records.is_empty();
            for mut record in reply.records {
                if record.sequence != self.after + 1 {
                    return Err(Failure::Stop("The helper returned events out of sequence.".into()));
                }
                record.at_ms = record.at_ms.saturating_sub(peer.skew_ms());
                if let Update::End(end) = &mut record.update {
                    self.finished = true;
                    self.deliver(peer, reply.download.as_deref(), end)?;
                } else if self.finished {
                    return Err(Failure::Stop("The helper changed the final event.".into()));
                }
                self.after = record.sequence;
                if !send(record) || self.finished {
                    return Ok(());
                }
            }
            if empty && !self.wait(INTERVAL) {
                break;
            }
        }
        Ok(())
    }
}

/// Run on a dedicated worker thread. The queue supplies its last committed
/// sequence on restart. A dropped controller detaches without killing the job.
pub fn run(
    link: &Link,
    spec: Spec,
    controls: Receiver<Control>,
    after: u64,
    mut blocked: impl FnMut(String) -> bool,
    mut send: impl FnMut(Record) -> bool,
) -> Result<(), String> {
    let order = Order::from_spec(&spec).map_err(|e| e.to_string())?;
    let pending = vec![Control::Keep(spec.keep_model)];
    let mut follow = Follow { spec: &spec, order, controls, pending, after, serial: 0, finished: false };
    let mut delay = Duration::from_secs(1);
    let mut reported = None;
    while follow.receive() {
        let Some(peer) = link.wait() else { continue };
        match follow.session(&peer, &mut send) {
            Ok(()) => break,
            Err(Failure::Stop(message)) => return Err(message),
            Err(Failure::Blocked(message)) => {
                // Read the same End again. A partial install may have moved some files already.
                if reported.as_ref() != Some(&message) {
                    if !blocked(message.clone()) {
                        break;
                    }
                    reported = Some(message);
                }
                if !follow.wait(delay) {
                    break;
                }
                delay = (delay * 2).min(Duration::from_secs(60));
            }
            Err(Failure::Retry) if !follow.wait(INTERVAL) => break,
            Err(Failure::Retry) => {}
        }
    }
    Ok(())
}

/// A receipt is idempotent. Retry it after reconnecting if its reply is lost.
pub fn ack(peer: &Peer, group: &str, sequence: u64) -> Result<(), String> {
    let key = token(group).map_err(|e| e.to_string())?;
    peer.call("worker.ack", json!([key, sequence]), TIMEOUT).map(|_| ())
}
