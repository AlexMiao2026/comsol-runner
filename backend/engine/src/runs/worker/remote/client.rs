//! A disconnect leaves the attempt and its launch key intact.
use super::activity::Phase;
use super::link::Link;
use super::{Batch, Control, End, Order, Prepared, Read, Record, Spec, Update, files, token};
use crate::relay::{Error, Peer};
use crate::runs::transfer;
use crate::runs::worker::{Event, RunError};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(45);
const INTERVAL: Duration = Duration::from_millis(250);

enum Failure {
    Retry,
    Blocked(String),
    Refused(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Closed | Error::Timeout | Error::Busy => Self::Retry,
            _ => Self::Refused(error.to_string()),
        }
    }
}

fn call<T: DeserializeOwned>(peer: &Peer, method: &str, body: Value) -> Result<T, Failure> {
    let value = peer.call_checked(method, body, TIMEOUT)?;
    serde_json::from_value(value).map_err(|e| Failure::Refused(e.to_string()))
}

fn transfer_error(peer: &Peer, message: String) -> Failure {
    if !peer.alive() || message == Error::Timeout.to_string() || message == Error::Busy.to_string() {
        Failure::Retry
    } else {
        Failure::Refused(message)
    }
}

struct Follow<'a> {
    spec: &'a Spec,
    activity: super::Activity,
    order: Order,
    controls: Receiver<Control>,
    pending: Vec<Control>,
    after: u64,
    serial: u64,
    finished: bool,
    possible_launch: bool,
    identity: Option<(u32, u64)>,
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

    fn wait(&mut self, delay: Duration, backoff: bool) -> bool {
        let start = Instant::now();
        loop {
            match self.controls.recv_timeout(delay.saturating_sub(start.elapsed())) {
                Ok(control) => {
                    if !self.finished {
                        self.queue(control);
                    }
                    // Repeated cap changes must not turn a refused request into a busy loop.
                    if backoff && start.elapsed() < delay {
                        continue;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return false,
                Err(RecvTimeoutError::Timeout) => {}
            }
            return true;
        }
    }

    fn deliver(&self, peer: &Peer, download: Option<&str>, end: &mut End) -> Result<(), Failure> {
        use transfer::PullError;
        let list = files::outputs(self.spec, end).map_err(|e| Failure::Refused(e.to_string()))?;
        if list.is_empty() {
            return Ok(());
        }
        let download = download.ok_or_else(|| Failure::Refused("Missing files.".into()))?;
        let stage = self.spec.category("other").join(format!(".download-{}", self.order.key));
        let blocked = |error: std::io::Error| Failure::Blocked(error.to_string());
        if !stage.try_exists().map_err(blocked)? {
            transfer::pull_checked(peer, download, &stage, &list).map_err(|error| match error {
                PullError::Invalid(message) => Failure::Refused(message),
                PullError::Relay(error) => error.into(),
                PullError::Local(error) => blocked(error),
            })?;
        }
        files::install(self.spec, &stage, &list, end).map_err(blocked)
    }

    fn session(&mut self, peer: &Peer, send: &mut impl FnMut(Record, bool) -> bool) -> Result<(), Failure> {
        if peer.replay() != self.order.replay {
            return Err(Failure::Refused(Error::Replay.to_string()));
        }
        self.activity.enter(Phase::Check);
        let prepared: Prepared =
            call(peer, "worker.prepare", json!([self.order, self.possible_launch, self.identity]))?;
        self.possible_launch |= prepared.serial > 0;
        if let Some(upload) = prepared.upload {
            transfer::push_with_progress(
                peer,
                &upload,
                &self.spec.folder,
                &self.order.inputs,
                |sent, total, reused, payload| self.activity.upload(sent, total, reused, payload),
            )
            .map_err(|e| transfer_error(peer, e))?;
        } else if !self.possible_launch {
            let total = self.order.inputs.iter().map(|entry| entry.bytes).sum();
            self.activity.upload(total, total, total, 0);
        }
        self.activity.enter(Phase::Launch);
        // A timed-out command may still be in flight on the old bridge.
        self.serial = self.serial.max(prepared.serial);
        while self.receive() {
            if !self.pending.is_empty() {
                self.serial =
                    self.serial.checked_add(1).ok_or_else(|| Failure::Refused("Too many controls.".into()))?;
            }
            let request = Read {
                logs: self.activity.logs.offsets(),
                key: self.order.key.clone(),
                after: self.after,
                serial: self.serial,
                controls: self.pending.clone(),
            };
            // The first read authorizes launch. A lost or refused reply proves nothing about the child.
            self.possible_launch = true;
            let reply: Batch = call(peer, "worker.read", json!(request))?;
            self.activity.logs.append(reply.logs).map_err(Failure::Refused)?;
            self.pending.clear();
            let empty = reply.records.is_empty();
            let mut records = reply.records.into_iter().peekable();
            while let Some(mut record) = records.next() {
                if record.sequence != self.after + 1 {
                    return Err(Failure::Refused("The helper returned events out of sequence.".into()));
                }
                record.at_ms = record.at_ms.saturating_sub(peer.skew_ms());
                if let Update::End(end) = &mut record.update {
                    self.finished = true;
                    self.deliver(peer, reply.download.as_deref(), end)?;
                } else if self.finished {
                    return Err(Failure::Refused("The helper changed the final event.".into()));
                }
                if let Update::Event(Event::Started { pid, created }) = &record.update {
                    let identity = (*pid, *created);
                    if self.identity.is_some_and(|id| id != identity) {
                        return Err(Failure::Refused("The helper returned a different process.".into()));
                    }
                    self.identity = Some(identity);
                }
                self.after = record.sequence;
                // Confirm the process identity before reading ahead. Drain the last
                // group before downloading files, even when delivery has to retry.
                let flush = matches!(record.update, Update::Event(Event::Started { .. }))
                    || record.sequence.is_multiple_of(super::EVENT_BATCH as u64)
                    || records.peek().is_none_or(|next| matches!(next.update, Update::End(_)));
                if !send(record, flush) || self.finished {
                    return Ok(());
                }
            }
            if empty && !self.wait(INTERVAL, false) {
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
    activity: super::Activity,
    mut report: impl FnMut(Update) -> bool,
    mut send: impl FnMut(Record, bool) -> bool,
) -> Result<(), RunError> {
    let possible_launch = spec.resume.is_some() || after > 0;
    let order = Order::from_spec(&spec).map_err(|e| {
        if possible_launch { RunError::Unconfirmed(e.to_string()) } else { RunError::BeforeLaunch(e.to_string()) }
    })?;
    let pending = vec![Control::Keep(spec.keep_model)];
    let key = order.key.clone();
    let mut follow = Follow {
        spec: &spec,
        activity,
        order,
        controls,
        pending,
        after,
        serial: 0,
        finished: false,
        possible_launch,
        identity: spec.resume.filter(|id| *id != (0, 0)),
    };
    let mut delay = Duration::from_secs(1);
    let mut reported = None;
    while follow.receive() {
        follow.activity.enter(Phase::Connect);
        let committed = follow.after;
        let result = match link.open(&key) {
            Ok(Some(task)) => follow.session(&task.peer, &mut send),
            Ok(None) => continue,
            Err(reason) => Err(Failure::Blocked(reason)),
        };
        if follow.after != committed {
            delay = Duration::from_secs(1);
            reported = None;
        }
        match result {
            Ok(()) => break,
            Err(Failure::Refused(message)) if !follow.possible_launch => {
                return Err(RunError::BeforeLaunch(message));
            }
            Err(Failure::Retry) if !follow.wait(INTERVAL, true) => break,
            Err(Failure::Retry) => {}
            Err(Failure::Refused(message) | Failure::Blocked(message)) => {
                if reported.as_ref() != Some(&message) {
                    let issue = if follow.finished {
                        Update::DeliveryBlocked(message.clone())
                    } else {
                        Update::Unconfirmed { reason: message.clone(), detached: false }
                    };
                    if !report(issue) {
                        break;
                    }
                    reported = Some(message);
                }
                if !follow.wait(delay, true) {
                    break;
                }
                delay = (delay * 2).min(Duration::from_secs(60));
            }
        }
    }
    Ok(())
}

/// A receipt is idempotent. Retry it after reconnecting if its reply is lost.
pub fn ack(peer: &Peer, group: &str, sequence: u64) -> Result<(), String> {
    let key = token(group).map_err(|e| e.to_string())?;
    peer.call("worker.ack", json!([key, sequence]), TIMEOUT).map(|_| ())
}
