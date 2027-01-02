//! Each helper reconnects independently. Verify registration and save hardware before scheduling.

#[cfg(test)]
mod tests;

use super::{COMMAND, Helper, Pin, Report, Sample, TIMEOUT, lifecycle, registered, transport};
use crate::settings::{self, probe::Description, python::Environments};
use crate::shared::doors::Order;
use crate::shared::history;
use crate::shared::{Result, now, seconds};
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::{command, worker::remote::Link};
use comsolq_shared::settings::{HelperState, Machine, Request as Settings};
use comsolq_shared::{Answer, Call, Request, queue};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(PartialEq)]
struct Target {
    id: String,
    address: String,
    pin: Pin,
    comsol: String,
}

struct Slot {
    target: Arc<Target>,
    allowed: Arc<AtomicBool>,
    stop: Sender<()>,
    link: Link,
    last: Option<(i64, Sample)>,
    core_groups: Vec<comsolq_shared::settings::CoreGroup>,
    python: Option<Environments>,
    connecting: bool,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.allowed.store(false, Ordering::Release);
        self.link.revoke();
        let _ = self.stop.send(());
    }
}

pub struct Update {
    target: Arc<Target>,
    // Measure freshness when the bridge receives the sample, before it waits for the queue writer.
    received_at: i64,
    event: Event,
}

enum Event {
    Up(Peer, Box<Description>, Report, Sender<()>),
    Usage(Report),
    Down(String),
    Shutdown(std::result::Result<HelperState, String>),
}

pub struct Hub<T> {
    orders: Sender<Order<T>>,
    slots: HashMap<String, Slot>,
    replay: bool,
    isolated: bool,
}

impl<T> Drop for Hub<T> {
    fn drop(&mut self) {
        // At shutdown, interrupt the active transports before the process exits.
        self.slots.clear();
    }
}

impl<T: Send + 'static> Hub<T> {
    pub fn new(orders: Sender<Order<T>>) -> Result<Self> {
        Ok(Self {
            orders,
            slots: HashMap::new(),
            replay: command::replay_home()?.is_some(),
            isolated: super::isolated_only(),
        })
    }

    fn registration(&self, db: &Connection, machine: &Machine) -> Result<Option<Pin>> {
        if machine.address.is_none() || (self.isolated && !self.replay) {
            return Ok(None);
        }
        Ok(registered(db, &machine.id)?.filter(|pin| pin.replay == self.replay && pin.folder == machine.folder))
    }

    pub fn request(&self, db: &mut Connection, by: history::By, machine: &Machine, connect: bool) -> Result<Answer> {
        if self.registration(db, machine)?.is_none() {
            return Ok(Answer::refused("Choose a registered helper in the same mode as this queue."));
        }
        lifecycle::request(db, by, machine, connect)
    }

    pub fn refresh(&mut self, db: &Connection, machines: &[Machine]) -> Result<HashMap<String, Link>> {
        let mut current = HashMap::new();
        for machine in machines {
            let Some(address) = &machine.address else { continue };
            if machine.helper == Some(HelperState::Stopped)
                || machine.helper == Some(HelperState::Failed) && !lifecycle::busy(db, &machine.id)?
            {
                continue;
            }
            let Some(pin) = self.registration(db, machine)? else { continue };
            let target = Arc::new(Target {
                id: machine.id.clone(),
                address: address.clone(),
                pin,
                comsol: machine.comsol.clone(),
            });
            let mut link = Link::default();
            let connecting = machine.helper == Some(HelperState::Connecting);
            if let Some(existing) = self.slots.get(&machine.id) {
                link = existing.link.clone();
                if existing.target == target && existing.connecting == connecting {
                    current.insert(machine.id.clone(), link);
                    continue;
                }
            }
            self.slots.remove(&machine.id);
            let (stop, cancel) = mpsc::channel();
            let allowed = Arc::new(AtomicBool::new(true));
            let mut owner = [0; 32];
            getrandom::fill(&mut owner).map_err(|e| e.to_string())?;
            let route = target.clone();
            link.configure(move |_, key| route.task(owner, key).map_err(|e| e.to_string()));
            let supervisor = Supervisor {
                target: target.clone(),
                owner,
                orders: self.orders.clone(),
                allowed: allowed.clone(),
                cancel,
            };
            thread::Builder::new().spawn(move || supervisor.run(connecting))?;
            self.slots.insert(
                machine.id.clone(),
                Slot {
                    target,
                    link: link.clone(),
                    stop,
                    allowed,
                    last: None,
                    core_groups: Vec::new(),
                    python: None,
                    connecting,
                },
            );
            current.insert(machine.id.clone(), link);
        }
        self.slots.retain(|id, _| current.contains_key(id));
        Ok(current)
    }

    pub fn drain(&self, db: &Connection, machines: &mut [Machine]) -> Result<()> {
        for machine in machines.iter_mut().filter(|m| m.online && m.helper == Some(HelperState::Draining)) {
            if lifecycle::busy(db, &machine.id)? {
                continue;
            }
            let Some(slot) = self.slots.get(&machine.id) else { continue };
            if slot.last.is_some_and(|(_, sample)| sample.busy) {
                continue;
            }
            let Some(peer) = slot.link.peer() else { continue };
            let target = slot.target.clone();
            let orders = self.orders.clone();
            lifecycle::save(db, &machine.id, Some(HelperState::Closing))?;
            machine.helper = Some(HelperState::Closing);
            let worker = thread::Builder::new().spawn(move || {
                let result = target.shutdown(&peer).map_err(|e| e.to_string());
                let update = Update { target, received_at: now(), event: Event::Shutdown(result) };
                let _ = orders.send(Order::Remote(Box::new(update)));
            });
            if let Err(error) = worker {
                lifecycle::save(db, &machine.id, Some(HelperState::Draining))?;
                machine.helper = Some(HelperState::Draining);
                return Err(error.into());
            }
        }
        Ok(())
    }

    /// Machine edits can race the arrival of a connection. Never grant a previous registration access.
    pub fn observe(&mut self, db: &Connection, update: Update, log: &crate::shared::log::Log) -> Result<bool> {
        let id = &update.target.id;
        let Some(slot) = self.slots.get_mut(id).filter(|s| Arc::ptr_eq(&s.target, &update.target)) else {
            return Ok(false);
        };
        match update.event {
            Event::Up(peer, mut info, report, accepted) => {
                if peer.alive() {
                    let groups = std::mem::take(&mut info.core_groups);
                    settings::connected(db, id, *info)?;
                    slot.core_groups = groups;
                    if slot.connecting || lifecycle::state(db, id)? == Some(HelperState::Failed) {
                        lifecycle::save(db, id, None)?;
                        slot.connecting = false;
                    }
                    slot.last = Some((update.received_at, report.sample));
                    slot.python = report.python_environments.map(Arc::new);
                    slot.link.set(Some(peer));
                    let _ = accepted.send(());
                    return Ok(true);
                }
            }
            Event::Usage(report) => {
                if slot.link.peer().is_some() {
                    slot.last = Some((update.received_at, report.sample));
                    if let Some(list) = report.python_environments {
                        slot.python = Some(Arc::new(list));
                    }
                }
            }
            Event::Down(reason) => {
                slot.link.set(None);
                slot.python = None;
                if let Some((last, _)) = slot.last {
                    db.execute("UPDATE machine SET seen_at=? WHERE id=?", rusqlite::params![last, id])?;
                }
                if lifecycle::state(db, id)? != Some(HelperState::Closing) {
                    log.write(&format!("Cannot reach {id}: {reason}"));
                }
                if slot.connecting {
                    lifecycle::save(db, id, Some(HelperState::Failed))?;
                    slot.connecting = false;
                    return Ok(true);
                }
            }
            Event::Shutdown(result) => {
                let state = result.unwrap_or_else(|error| {
                    log.write(&format!("Could not stop {id}: {error}"));
                    HelperState::Failed
                });
                if state == HelperState::Draining
                    && let Some((_, sample)) = &mut slot.last
                {
                    // Wait for a fresh usage report before asking again.
                    sample.busy = true;
                }
                lifecycle::save(db, id, Some(state))?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn python_environments(&self, id: &str) -> Option<Environments> {
        let slot = self.slots.get(id)?;
        slot.link.peer()?;
        slot.python.clone()
    }

    pub fn samples(&self, machines: &mut [Machine]) -> HashMap<String, Sample> {
        let mut active = HashMap::new();
        for machine in machines.iter_mut().filter(|m| m.address.is_some()) {
            machine.online = false;
            let Some(slot) = self.slots.get(&machine.id) else { continue };
            let Some((last, sample)) = slot.last else { continue };
            machine.core_groups.clone_from(&slot.core_groups);
            machine.others = sample.usage;
            machine.disk = sample.disk;
            machine.disk_total = sample.total;
            machine.last_seen = seconds(last);
            machine.online = slot.link.peer().is_some();
            if machine.online {
                active.insert(machine.id.clone(), sample);
            }
        }
        active
    }
}

impl Target {
    fn verify(&self, peer: &Peer) -> Result<Helper> {
        let helper = Helper::read(peer)?;
        if helper.pin != self.pin || helper.info.comsol != self.comsol {
            return Err("Unexpected helper, job folder or COMSOL installation.".into());
        }
        Ok(helper)
    }

    fn task(&self, owner: super::Owner, key: &str) -> Result<Peer> {
        let peer = transport::connect(&self.address, |_, _, _| Err("Use the management connection.".into()))?;
        self.verify(&peer)?;
        peer.call("helper.task", json!([self.pin, owner, key]), TIMEOUT)?;
        Ok(peer)
    }

    fn shutdown(&self, peer: &Peer) -> Result<HelperState> {
        let token = peer.call("helper.prepareStop", Value::Null, TIMEOUT)?;
        if token.is_null() {
            // A command on the helper is still transferring files.
            return Ok(HelperState::Draining);
        }
        let token = token.as_str().ok_or("No shutdown token.")?;
        transport::control(&self.address, &self.pin, Some(token.into()))?;
        Ok(HelperState::Stopped)
    }
}

struct Supervisor<T> {
    owner: super::Owner,
    target: Arc<Target>,
    orders: Sender<Order<T>>,
    allowed: Arc<AtomicBool>,
    cancel: Receiver<()>,
}

impl<T: Send + 'static> Supervisor<T> {
    fn send(&self, event: Event) -> Result<()> {
        let update = Update { target: self.target.clone(), received_at: now(), event };
        self.orders.send(Order::Remote(Box::new(update))).map_err(|_| "The queue stopped.".into())
    }

    fn run(self, start: bool) {
        if start
            && let Err(error) = transport::control(&self.target.address, &self.target.pin, None)
            && (self.send(Event::Down(error.to_string())).is_err() || !self.wait(1))
        {
            return;
        }
        let mut delay = 1;
        while self.allowed.load(Ordering::Acquire) {
            let access = Access {
                machine: self.target.id.clone(),
                orders: self.orders.clone(),
                allowed: self.allowed.clone(),
                verified: Arc::default(),
                watcher: Mutex::default(),
            };
            let verified = access.verified.clone();
            let outcome =
                transport::connect(&self.target.address, move |peer, method, body| access.handle(peer, method, body))
                    .and_then(|peer| {
                        let result = self.follow(&peer, &verified);
                        peer.close();
                        result
                    });
            if *verified.lock().unwrap() {
                delay = 1;
            }
            let reason = match outcome {
                Ok(()) => break,
                Err(e) if delay == 1 => e.to_string(),
                Err(_) => String::new(),
            };
            if (!reason.is_empty() && self.send(Event::Down(reason)).is_err()) || !self.wait(delay) {
                break;
            }
            delay = (delay * 2).min(15);
        }
    }

    fn wait(&self, seconds: u64) -> bool {
        matches!(self.cancel.recv_timeout(Duration::from_secs(seconds)), Err(RecvTimeoutError::Timeout))
    }

    fn follow(&self, peer: &Peer, verified: &Mutex<bool>) -> Result<()> {
        let helper = self.target.verify(peer)?;
        if !self.allowed.load(Ordering::Acquire) {
            return Ok(());
        }
        // Attach can trigger requests before registration is accepted. Hold them until then.
        {
            let mut ready = verified.lock().unwrap();
            self.attach(peer, helper).inspect_err(|_| peer.close())?;
            *ready = true;
        }
        while self.wait(1) {
            let sample = peer.call("helper.sample", Value::Null, TIMEOUT)?;
            self.send(Event::Usage(Report::read(sample)?))?;
        }
        Ok(())
    }

    fn attach(&self, peer: &Peer, helper: Helper) -> Result<()> {
        let sample = peer.call("helper.attach", json!([helper.pin, self.owner]), TIMEOUT)?;
        let (accepted, ready) = mpsc::channel();
        self.send(Event::Up(peer.clone(), Box::new(helper.info), Report::read(sample)?, accepted))?;
        ready.recv_timeout(TIMEOUT).map_err(|_| "Could not register the helper.")?;
        Ok(())
    }
}

struct Access<T> {
    machine: String,
    orders: Sender<Order<T>>,
    allowed: Arc<AtomicBool>,
    verified: Arc<Mutex<bool>>,
    watcher: Mutex<Option<Receiver<Answer>>>,
}

type Reply<T> = std::result::Result<T, String>;

// Close first so a lost queue cannot turn a pending wait into a refusal.
fn disconnect(peer: &Peer) -> String {
    peer.close();
    "The queue stopped.".into()
}

fn receive(peer: &Peer, replies: &Receiver<Answer>, timeout: Duration, late: &str) -> Reply<Answer> {
    replies.recv_timeout(timeout).map_err(|error| match error {
        RecvTimeoutError::Disconnected => disconnect(peer),
        RecvTimeoutError::Timeout => late.into(),
    })
}

impl<T> Access<T> {
    fn handle(&self, peer: &Peer, method: &str, body: Value) -> Reply<Value> {
        if !*self.verified.lock().unwrap() {
            return Err("The helper is not registered.".into());
        }
        self.check_link(peer)?;
        match method {
            "queue.ask" => {
                let call: Call = serde_json::from_value(body).map_err(|e| e.to_string())?;
                if !matches!(
                    &call.request,
                    Request::State
                        | Request::Queue(
                            queue::Request::Pause { .. }
                                | queue::Request::Timeline { .. }
                                | queue::Request::TimelinePeriods
                                | queue::Request::TimelineRange { .. }
                                | queue::Request::Progress { .. }
                                | queue::Request::Changes { .. }
                        )
                        | Request::Settings(Settings::Change { .. } | Settings::Record { .. })
                        | Request::Files(_)
                ) {
                    return Err("Make this request on the computer with the queue.".into());
                }
                Ok(json!(self.ask(peer, call, Default::default())?))
            }
            "queue.watch" => {
                let mut watcher = self.watcher.lock().unwrap();
                if body == true {
                    let (states, news) = mpsc::sync_channel(1);
                    self.send(peer, Order::Watch { states })?;
                    *watcher = Some(news);
                }
                let news = watcher.as_ref().ok_or("No subscription.")?;
                Ok(json!(receive(peer, news, TIMEOUT, "No queue update.")?))
            }
            "queue.unwatch" => {
                self.watcher.lock().unwrap().take();
                Ok(Value::Null)
            }
            m if m.starts_with("gateway.") => {
                crate::gateway::receive(peer, &self.machine, method, body, |call, intake| self.ask(peer, call, intake))
            }
            _ => Err("Unknown queue request.".into()),
        }
    }

    fn check_link(&self, peer: &Peer) -> Reply<()> {
        if !self.allowed.load(Ordering::Acquire) || !peer.alive() {
            return Err(disconnect(peer));
        }
        Ok(())
    }

    fn send(&self, peer: &Peer, order: Order<T>) -> Reply<()> {
        // Registration can be revoked while the gateway is receiving files.
        self.check_link(peer)?;
        self.orders.send(order).map_err(|_| disconnect(peer))
    }

    fn ask(&self, peer: &Peer, call: Call, intake: crate::gateway::Intake) -> Reply<Answer> {
        if matches!(call.request, Request::Quit | Request::Watch | Request::Notify) {
            return Err("This request cannot be forwarded.".into());
        }
        let (answer, reply) = mpsc::channel();
        self.send(peer, Order::Ask { call, answer, intake })?;
        receive(peer, &reply, COMMAND, "No response from the queue.")
    }
}
