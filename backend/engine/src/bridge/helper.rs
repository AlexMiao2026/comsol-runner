//! The two listeners have different protocols. The public one keeps answering even without a queue.

use super::{COMMAND, Helper, Pin, Sample, TIMEOUT};
use crate::settings::{Computer, probe};
use crate::shared::doors::{self, Order};
use crate::shared::{Result, job_folder, log::Log};
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::{
    command,
    transfer::Transfers,
    worker::{self, remote::Server},
};
use comsolq_shared::connection::Listener;
use comsolq_shared::{Answer, Call, Request};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;

const IDENTITY: &str = "helper.json";

/// A window starting this executable with no arguments must never open a second queue.
pub fn installed(home: &Path) -> Result<bool> {
    match home.join(IDENTITY).symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if home.join("bridge").try_exists()? {
                return Err("The helper identity is missing. Restore it before starting.".into());
            }
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

pub(super) fn read_pin(home: &Path) -> Result<Pin> {
    let file = worker::open_regular(&home.join(IDENTITY))?;
    if file.metadata()?.len() > 16384 {
        return Err("Invalid helper identity.".into());
    }
    Ok(serde_json::from_reader(file)?)
}

pub(super) fn identity(home: &Path, folder: &str, replay: bool) -> Result<Pin> {
    if installed(home)? {
        let pin = read_pin(home)?;
        if pin.replay != replay || pin.folder != folder {
            return Err("The helper's run mode or job folder has changed.".into());
        }
        return Ok(pin);
    }
    let mut id = [0; 16];
    getrandom::fill(&mut id).map_err(|e| io::Error::other(e.to_string()))?;
    let pin = Pin { id: format!("{:032x}", u128::from_be_bytes(id)), folder: folder.into(), replay };
    let mut file = tempfile::NamedTempFile::new_in(home)?;
    serde_json::to_writer(&mut file, &pin)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(home.join(IDENTITY))?;
    Ok(pin)
}

type Queue = Arc<Mutex<Option<Peer>>>;

struct Service {
    queue: Queue,
    helper: Helper,
    orders: mpsc::Sender<Order<SyncSender<Sample>>>,
    server: Server,
    transfers: Transfers,
}

impl Service {
    fn sample(computer: &mut Computer, folder: &Path) -> Sample {
        computer.look();
        let (disk, total) = computer.disk(folder);
        Sample {
            usage: computer.in_use(),
            disk,
            total,
            commit_free_mb: worker::commit_free_mb(),
            commit_total_mb: worker::commit_total_mb(),
            gpu_used_mb: computer.gpu_used_mb,
            gpu_free_mb: computer.gpu_free_mb,
        }
    }

    fn usage(&self) -> std::result::Result<Value, String> {
        let (reply, sample) = mpsc::sync_channel(1);
        self.orders.send(Order::Finished(Box::new(reply))).map_err(|_| "The helper stopped.")?;
        Ok(json!(sample.recv_timeout(TIMEOUT).map_err(|_| "No usage reading.")?))
    }

    fn handle(
        &self,
        attached: &AtomicBool,
        peer: &Peer,
        method: &str,
        body: Value,
    ) -> std::result::Result<Value, String> {
        match method {
            "helper.info" => Ok(json!(self.helper)),
            "helper.attach" => {
                let pin: Pin = serde_json::from_value(body).map_err(|e| e.to_string())?;
                if pin != self.helper.pin {
                    return Err("The queue expected another helper.".into());
                }
                let mut queue = self.queue.lock().unwrap();
                if queue.as_ref().is_some_and(Peer::alive) {
                    return Err("Another queue is using this helper.".into());
                }
                *queue = Some(peer.clone());
                attached.store(true, Ordering::Release);
                drop(queue);
                self.usage()
            }
            _ if !attached.load(Ordering::Acquire) || !peer.alive() => Err("The queue has not connected.".into()),
            "helper.sample" => self.usage(),
            m if m.starts_with("transfer.") => self.transfers.handle(m, body),
            m if m.starts_with("gateway.") => crate::gateway::deliver(&self.transfers, m, body),
            m if m.starts_with("worker.") => self.server.handle(peer, m, body),
            _ => Err("Unknown helper request.".into()),
        }
    }

    fn listen(self: Arc<Self>, listener: Listener) {
        // Keep read-only checks alive until the caller has read the reply.
        let mut connections = Vec::new();
        loop {
            let connection = doors::accept(&listener);
            connections.retain(Peer::alive);
            if connections.len() >= 8 {
                continue;
            }
            let service = self.clone();
            let attached = AtomicBool::new(false);
            if let Ok(peer) = Peer::accept(connection, self.helper.pin.replay, move |peer, method, body| {
                service.handle(&attached, peer, method, body)
            }) {
                connections.push(peer);
            }
        }
    }
}

pub fn helper(home: &Path, listener: Listener, log: &Log) -> Result<()> {
    if home.join("runner.db").try_exists()? {
        return Err("This computer already holds a queue.".into());
    }
    let replay = command::replay_home()?;
    if replay.is_none() && std::env::var_os("COMSOLQ_HOME").is_some() {
        return Err("A helper in a test home requires replay.".into());
    }
    let mut computer = Computer::read()?;
    let info = probe::description(&computer);
    probe::validate(&info)?;
    let pin = identity(home, &info.folder, replay.is_some())?;
    let folder = replay.map_or_else(|| Path::new(&info.folder).to_owned(), |root| root.join("jobs"));
    let transfers = Transfers::default();
    let server = Server::new(folder, info.comsol.clone().into(), transfers.clone())?;
    let queue: Queue = Arc::default();
    let (orders, inbox) = doors::open(listener);
    let disk = job_folder();
    let service = Arc::new(Service {
        queue: queue.clone(),
        helper: Helper { pin, info },
        orders,
        server,
        transfers: transfers.clone(),
    });
    worker::ensure_folder(&home.join("bridge"))?;
    let bridge = Listener::bind(&home.join("bridge"))?;
    thread::Builder::new().spawn(move || service.listen(bridge))?;
    log.write("Helper started.");
    let (watch, watchers) = mpsc::channel();
    thread::Builder::new().spawn(move || follow(watchers))?;
    for order in inbox {
        if let Order::Finished(reply) = &order {
            let _ = reply.try_send(Service::sample(&mut computer, &disk));
            continue;
        }
        if let Order::Ask { call, answer, .. } = &order
            && call.request == Request::Quit
        {
            log.stopped_by(&call.who);
            let _ = answer.send(Answer::done("The helper stops.", None));
            break;
        }
        let Some(peer) = queue.lock().unwrap().clone().filter(Peer::alive) else {
            // Closing the local request reports exit 5, including when a watcher needs to reconnect.
            continue;
        };
        match order {
            Order::Ask { call, answer, .. } => {
                let transfers = transfers.clone();
                thread::Builder::new().spawn(move || {
                    let result = forward(&peer, &transfers, call);
                    if result.is_ok() || peer.alive() {
                        let _ = answer.send(result.unwrap_or_else(Answer::refused));
                    }
                })?;
            }
            Order::Watch { states } => watch.send((peer, states))?,
            _ => unreachable!(),
        }
    }
    log.finish();
    Ok(())
}

fn forward(peer: &Peer, transfers: &Transfers, call: Call) -> std::result::Result<Answer, String> {
    if matches!(call.request, Request::Work(_) | Request::Undo { .. }) {
        return crate::gateway::forward(peer, transfers, call);
    }
    let answer = peer.call("queue.ask", json!(call), COMMAND)?;
    serde_json::from_value(answer).map_err(|e| e.to_string())
}

// Share a single upstream subscription between any number of local windows and agents.
fn follow(watchers: Receiver<(Peer, SyncSender<Answer>)>) {
    while let Ok((peer, first)) = watchers.recv() {
        let mut clients = vec![first];
        let mut reset = true;
        while !clients.is_empty() {
            let Ok(value) = peer.call("queue.watch", json!(reset), TIMEOUT) else { break };
            let Ok(answer @ Answer::State(_)) = serde_json::from_value(value) else { break };
            reset = false;
            clients.extend(watchers.try_iter().map(|(_, sender)| sender));
            clients.retain(|sender| !matches!(sender.try_send(answer.clone()), Err(TrySendError::Disconnected(_))));
        }
        let _ = peer.call("queue.unwatch", Value::Null, TIMEOUT);
    }
}
