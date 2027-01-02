//! The two listeners have different protocols. The public one keeps answering even without a queue.

use super::{COMMAND, GpuLoad, Helper, Pin, Report, Sample, TIMEOUT};
use crate::settings::{Computer, probe, python::Advertisement};
use crate::shared::doors::{self, Order};
use crate::shared::preparation::{self, PreparationQueue};
use crate::shared::{Result, job_folder, log::Log};
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::{
    command, python,
    transfer::Transfers,
    worker::{self, remote::Server},
};
use comsolq_shared::connection::Listener;
use comsolq_shared::{Answer, Request, settings, starting};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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

type Queue = Arc<Mutex<Option<(super::Owner, Peer)>>>;

enum Role {
    Manager,
    Task(Task),
}

struct Task {
    owner: super::Owner,
    key: String,
    transfer: Mutex<Option<String>>,
}

impl Task {
    fn request(
        &self,
        service: &Service,
        peer: &Peer,
        method: &str,
        body: Value,
        block: &mut Option<Vec<u8>>,
    ) -> std::result::Result<Value, String> {
        // A reconnect by the same queue keeps live attempts. A new owner fences old readers.
        if service.queue.lock().unwrap().as_ref().is_none_or(|(owner, _)| *owner != self.owner) {
            return Err("The queue changed.".into());
        }
        let mut transfer = self.transfer.lock().unwrap();
        if method.starts_with("transfer.") {
            if transfer.as_ref().is_none_or(|token| body["token"].as_str() != Some(token)) {
                return Err("This transfer belongs to another attempt.".into());
            }
            return service.transfers.handle(method, body, block);
        }
        let (key, field) = match method {
            "worker.prepare" => (&body[0]["key"], "upload"),
            "worker.read" => (&body["key"], "download"),
            _ => return Err("This connection only serves one attempt.".into()),
        };
        if key.as_str() != Some(&self.key) {
            return Err("Unexpected attempt on this connection.".into());
        }
        let answer = service.server.handle(peer, method, body)?;
        *transfer = answer[field].as_str().map(str::to_owned);
        Ok(answer)
    }
}

struct Stop {
    token: String,
    peer: Peer,
    expires: Instant,
}

/// Issuing a stop token and admitting a file command must be mutually exclusive.
#[derive(Default)]
struct Commands {
    active: Arc<()>,
    stop: Option<Stop>,
    stopping: bool,
}

impl Commands {
    fn idle(&self) -> bool {
        Arc::strong_count(&self.active) == 1
    }

    fn pending(&mut self) -> Option<&Stop> {
        if self.stop.as_ref().is_some_and(|stop| Instant::now() >= stop.expires || !stop.peer.alive()) {
            self.stop = None;
        }
        self.stop.as_ref()
    }

    fn uses_gateway(request: &Request) -> bool {
        matches!(request, Request::Work(_) | Request::Undo { .. })
    }

    fn admit(&mut self, request: &Request) -> Result<Option<Arc<()>>> {
        if !Self::uses_gateway(request) {
            return Ok(None);
        }
        if self.stopping || self.pending().is_some() {
            return Err("The helper is stopping. Reconnect it before starting another command.".into());
        }
        Ok(Some(self.active.clone()))
    }

    fn prepare(&mut self, peer: &Peer) -> std::result::Result<Value, String> {
        if self.stopping || !self.idle() || !peer.alive() || self.pending().is_some() {
            return Ok(Value::Null);
        }
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        // The control process has at most 40 seconds to complete the second step.
        let expires = Instant::now() + Duration::from_secs(40);
        self.stop = Some(Stop { token: token.clone(), peer: peer.clone(), expires });
        Ok(Value::String(token))
    }

    fn confirm(&mut self, token: &str) -> bool {
        if self.pending().is_none_or(|stop| stop.token != token) {
            return false;
        }
        self.stop = None;
        true
    }
}

#[derive(Default)]
struct Session {
    role: OnceLock<Role>,
    python: Mutex<Advertisement>,
}

struct Service {
    queue: Queue,
    commands: Arc<Mutex<Commands>>,
    helper: Helper,
    orders: mpsc::Sender<Order<SyncSender<Sample>>>,
    server: Server,
    transfers: Transfers,
}

impl Service {
    fn idle(&self) -> bool {
        self.commands.lock().unwrap().idle() && self.server.idle()
    }

    fn stop(&self, home: &Path, token: &str) -> Result<()> {
        let mut commands = self.commands.lock().unwrap();
        if !commands.confirm(token) {
            return Err("Only the attached queue can request a stop.".into());
        }
        if !commands.idle() || !self.server.idle() || read_pin(home)? != self.helper.pin {
            return Err("The helper is busy or its connection changed.".into());
        }
        if !self.helper.pin.replay && std::env::var_os("COMSOLQ_HOME").is_none() {
            starting::login(home, starting::Login::Disable)?;
        }
        commands.stopping = true;
        Ok(())
    }

    fn sample(&self, computer: &mut Computer, folder: &Path) -> Sample {
        computer.look();
        let (disk, total) = computer.disk(folder);
        let commit = computer.commit_mb;
        Sample {
            busy: !self.idle(),
            usage: computer.in_use(),
            disk,
            total,
            commit_free_mb: commit.map(|c| c.0),
            commit_total_mb: commit.map(|c| c.1),
            gpu_used_mb: computer.gpu_used_mb,
            gpu_free_mb: computer.gpu_free_mb,
            gpu_load: computer.gpu_load.and_then(|load| {
                let age_ms = u32::try_from(crate::shared::now() - load.at_ms).ok()?;
                Some(GpuLoad { age_ms, percent: load.percent })
            }),
        }
    }

    fn usage(&self, session: &Session) -> std::result::Result<Value, String> {
        let (reply, sample) = mpsc::sync_channel(1);
        self.orders.send(Order::Finished(Box::new(reply))).map_err(|_| "The helper stopped.")?;
        let sample = sample.recv_timeout(TIMEOUT).map_err(|_| "No usage reading.")?;
        let python_environments =
            python::cached_environments().and_then(|env| session.python.lock().unwrap().update(env));
        Ok(json!(Report { sample, python_environments }))
    }

    fn handle(
        &self,
        session: &Session,
        peer: &Peer,
        method: &str,
        body: Value,
        block: &mut Option<Vec<u8>>,
    ) -> std::result::Result<Value, String> {
        if !peer.alive() {
            return Err("The connection closed.".into());
        }
        if let Some(Role::Task(task)) = session.role.get() {
            return task.request(self, peer, method, body, block);
        }
        match method {
            "helper.info" => Ok(json!(self.helper)),
            "helper.attach" => {
                let (pin, owner): (Pin, super::Owner) = serde_json::from_value(body).map_err(|e| e.to_string())?;
                if pin != self.helper.pin {
                    return Err("The queue expected another helper.".into());
                }
                let mut queue = self.queue.lock().unwrap();
                if queue.as_ref().is_some_and(|(_, manager)| manager.alive()) {
                    return Err("Another queue is using this helper.".into());
                }
                session.role.set(Role::Manager).map_err(|_| "Already attached.")?;
                self.commands.lock().unwrap().stop = None;
                if queue.as_ref().is_some_and(|(id, _)| *id != owner) {
                    self.transfers.forget_inputs();
                }
                *queue = Some((owner, peer.clone()));
                drop(queue);
                self.usage(session)
            }
            "helper.task" => {
                let (pin, owner, key): (Pin, super::Owner, String) =
                    serde_json::from_value(body).map_err(|e| e.to_string())?;
                let queue = self.queue.lock().unwrap();
                if pin != self.helper.pin || queue.as_ref().is_none_or(|(id, manager)| *id != owner || !manager.alive())
                {
                    return Err("The task does not belong to the attached queue.".into());
                }
                worker::remote::check_key(&key).map_err(|e| e.to_string())?;
                let task = Task { owner, key, transfer: Mutex::default() };
                session.role.set(Role::Task(task)).map_err(|_| "Already attached.")?;
                Ok(Value::Null)
            }
            _ if !matches!(session.role.get(), Some(Role::Manager)) => Err("The queue has not connected.".into()),
            "helper.sample" => self.usage(session),
            "helper.prepareStop" => {
                let mut commands = self.commands.lock().unwrap();
                if !self.server.idle() {
                    return Ok(Value::Null);
                }
                commands.prepare(peer)
            }
            m if m.starts_with("transfer.") => self.transfers.handle(m, body, block),
            m if m.starts_with("gateway.") => crate::gateway::deliver(&self.transfers, m, body),
            "worker.ack" => self.server.handle(peer, method, body),
            _ => Err("Unknown helper request.".into()),
        }
    }

    fn listen(self: Arc<Self>, listener: Listener) {
        // Keep read-only checks alive until the caller has read the reply.
        let mut connections = Vec::new();
        loop {
            let connection = doors::accept(&listener);
            connections.retain(Peer::alive);
            // Allow a replacement connection per core while a dead transport expires.
            if connections.len() >= 8 + 2 * self.helper.info.cores as usize {
                continue;
            }
            let service = self.clone();
            let session = Session::default();
            if let Ok(peer) =
                Peer::accept_blocks(connection, self.helper.pin.replay, move |peer, method, body, block| {
                    service.handle(&session, peer, method, body, block)
                })
            {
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
    if replay.is_none() && super::isolated_only() {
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
    let commands = Arc::new(Mutex::new(Commands::default()));
    let admission = commands.clone();
    let (orders, inbox) = doors::open(listener, move |request| admission.lock().unwrap().admit(request));
    let disk = job_folder();
    let service = Arc::new(Service {
        queue: queue.clone(),
        commands,
        helper: Helper { pin, info },
        orders,
        server,
        transfers: transfers.clone(),
    });
    worker::ensure_folder(&home.join("bridge"))?;
    let bridge = Listener::bind(&home.join("bridge"))?;
    let incoming = service.clone();
    thread::Builder::new().spawn(move || incoming.listen(bridge))?;
    log.write("Helper started.");
    let (watch, watchers) = mpsc::channel();
    thread::Builder::new().spawn(move || follow(watchers))?;
    let submissions = PreparationQueue::new();
    for order in inbox {
        if let Order::Finished(reply) = &order {
            let _ = reply.try_send(service.sample(&mut computer, &disk));
            continue;
        }
        if let Order::Ask { call, answer, .. } = &order
            && matches!(call.request, Request::Quit | Request::Settings(settings::Request::QuitHelper { .. }))
        {
            if let Request::Settings(settings::Request::QuitHelper { token }) = &call.request
                && let Err(error) = service.stop(home, token)
            {
                let _ = answer.send(Answer::refused(error.to_string()));
                continue;
            }
            log.stopped_by(&call.who);
            let _ = answer.send(Answer::done("The helper stops.", None));
            break;
        }
        let Some(peer) = queue.lock().unwrap().clone().map(|(_, peer)| peer).filter(Peer::alive) else {
            // Closing the local request reports exit 5, including when a watcher needs to reconnect.
            continue;
        };
        match order {
            Order::Ask { call, answer, intake } => {
                let transfers = transfers.clone();
                // Queue before opening transfers, leaving relay capacity for state and control messages.
                let prepare = matches!(&call.request, Request::Work(req) if preparation::needed(&req.action));
                let refused = answer.clone();
                let forward = move || {
                    if !peer.alive() {
                        return;
                    }
                    let result = if Commands::uses_gateway(&call.request) {
                        crate::gateway::forward(&peer, &transfers, call, intake)
                    } else {
                        peer.call("queue.ask", json!(call), COMMAND).and_then(forwarded_answer)
                    };
                    if result.is_ok() || peer.alive() {
                        let _ = answer.send(result.unwrap_or_else(Answer::refused));
                    }
                };
                if prepare {
                    if let Err(error) = submissions.schedule(forward) {
                        let _ = refused.send(Answer::refused(error.to_string()));
                    }
                } else {
                    thread::Builder::new().spawn(forward)?;
                }
            }
            Order::Watch { states } | Order::Notify { states } => watch.send((peer, states))?,
            _ => unreachable!(),
        }
    }
    log.finish();
    Ok(())
}

fn forwarded_answer(value: Value) -> std::result::Result<Answer, String> {
    let mut answer = serde_json::from_value(value).map_err(|e| e.to_string())?;
    if let Answer::State(state) = &mut answer {
        state.via_helper = true;
    }
    Ok(answer)
}

// Share a single upstream subscription between any number of local windows and agents.
fn follow(watchers: Receiver<(Peer, SyncSender<Answer>)>) {
    while let Ok((peer, first)) = watchers.recv() {
        let mut clients = vec![(first, true)];
        let mut latest = None;
        while !clients.is_empty() {
            let Ok(value) = peer.call("queue.watch", json!(latest.is_none()), TIMEOUT) else { break };
            let Ok(answer) = forwarded_answer(value) else { break };
            match (&answer, &mut latest) {
                (Answer::State(state), _) => latest = Some(state.clone()),
                (Answer::Pulse(update), Some(state)) => update.clone().apply(state),
                _ => break,
            }
            clients.extend(watchers.try_iter().map(|(_, sender)| (sender, true)));
            clients.retain_mut(|(sender, reset)| {
                let value = if *reset { Answer::State(latest.as_ref().unwrap().clone()) } else { answer.clone() };
                *reset = match sender.try_send(value) {
                    Ok(()) => false,
                    Err(TrySendError::Full(_)) => true,
                    Err(TrySendError::Disconnected(_)) => return false,
                };
                true
            });
        }
        let _ = peer.call("queue.unwatch", Value::Null, TIMEOUT);
    }
}

#[test]
fn only_the_forwarded_copy_of_a_state_marks_the_helper_connection() {
    let local = Answer::State(Box::default());
    let value = json!(local);
    assert!(value["state"].get("viaHelper").is_none());
    assert_eq!(serde_json::from_value::<Answer>(value.clone()).unwrap(), local);
    let remote = forwarded_answer(value).unwrap();
    assert_eq!(json!(remote)["state"]["viaHelper"], true);
    let done = Answer::done("Changed.", None);
    assert_eq!(forwarded_answer(json!(done)).unwrap(), done);
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_shared::connection::Connection;
    use comsolq_shared::work::{self, Action, Context};

    fn peers() -> Result<(Peer, Peer)> {
        let folder = tempfile::tempdir()?;
        let listener = Listener::bind(folder.path())?;
        let incoming = thread::spawn(move || Peer::accept(listener.accept().unwrap(), true, |_, _, _| unreachable!()));
        let peer = Peer::accept(Connection::open(folder.path())?, true, |_, _, _| unreachable!())?;
        Ok((peer, incoming.join().unwrap()?))
    }

    #[test]
    fn task_connections_are_bound_to_one_owner_and_attempt() -> Result<()> {
        let root = tempfile::tempdir_in(command::replay_home()?.unwrap_or_else(std::env::temp_dir))?;
        let transfers = Transfers::default();
        let server = Server::new(root.path().canonicalize()?, Default::default(), transfers.clone())?;
        let info = probe::description(&Computer::read()?);
        let pin = Pin { id: "a".repeat(32), folder: info.folder.clone(), replay: true };
        let (manager, _control) = peers()?;
        let (peer, _reader) = peers()?;
        let owner = [1u8; 32];
        let other = [2u8; 32];
        let service = Service {
            queue: Arc::new(Mutex::new(Some((owner, manager.clone())))),
            commands: Arc::default(),
            helper: Helper { pin: pin.clone(), info },
            orders: mpsc::channel().0,
            server,
            transfers,
        };
        let session = Session::default();
        let call = |method, body| service.handle(&session, &peer, method, body, &mut None);
        let key = "A".repeat(32);
        assert!(call("helper.task", json!([pin, other, key])).is_err());
        assert!(call("helper.task", json!([pin, owner, "invalid"])).is_err());
        call("helper.task", json!([pin, owner, key]))?;
        assert!(call("helper.attach", json!([pin, owner])).is_err());
        assert!(call("worker.ack", json!(key)).is_err());
        assert!(call("transfer.read", json!({"token": "unrelated"})).is_err());
        manager.close();
        let wrong = json!({"key": "B".repeat(32)});
        assert_eq!(call("worker.read", wrong.clone()).unwrap_err(), "Unexpected attempt on this connection.");
        service.queue.lock().unwrap().as_mut().unwrap().0 = other;
        assert_eq!(call("worker.read", wrong).unwrap_err(), "The queue changed.");
        Ok(())
    }

    #[test]
    fn stop_waits_for_file_commands_and_blocks_only_new_gateway_requests() -> Result<()> {
        let (peer, other) = peers()?;
        let mut commands = Commands::default();
        let work = work::Request { action: Action::Mine, context: Context::owner() }.into();
        let undo = Request::Undo { number: 1, context: Context::owner() };
        let running = commands.admit(&work)?.unwrap();
        assert_eq!(commands.prepare(&peer)?, Value::Null);
        drop(running);
        let token = commands.prepare(&peer)?;
        assert!(!commands.confirm("wrong"));
        assert!(commands.admit(&work).is_err());
        assert!(commands.admit(&undo).is_err());
        assert!(commands.admit(&Request::State)?.is_none());
        assert_eq!(commands.prepare(&peer)?, Value::Null);
        assert!(commands.confirm(token.as_str().unwrap()));
        assert!(!commands.confirm(token.as_str().unwrap()));
        peer.close();
        other.close();
        Ok(())
    }

    #[test]
    fn expired_or_disconnected_stop_cannot_block_commands_or_stop_a_new_connection() -> Result<()> {
        let (peer, other) = peers()?;
        let mut commands = Commands::default();
        let undo = Request::Undo { number: 1, context: Context::owner() };
        let expired = commands.prepare(&peer)?;
        commands.stop.as_mut().unwrap().expires = Instant::now();
        assert!(commands.admit(&undo)?.is_some());
        assert!(!commands.confirm(expired.as_str().unwrap()));
        let lost = commands.prepare(&peer)?;
        peer.close();
        other.close();
        assert!(commands.admit(&undo)?.is_some());
        let (next, other) = peers()?;
        let new = commands.prepare(&next)?;
        assert!(!commands.confirm(lost.as_str().unwrap()));
        assert!(commands.confirm(new.as_str().unwrap()));
        next.close();
        other.close();
        Ok(())
    }
}
