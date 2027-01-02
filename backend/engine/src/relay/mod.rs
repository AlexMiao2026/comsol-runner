//! Separate readers and writers let handlers call back while replies and heartbeats continue.

mod io;
#[cfg(test)]
mod tests;
mod wire;

use comsolq_shared::connection::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wire::{Frame, now_ms};

const HEARTBEAT: Duration = Duration::from_secs(5);
const SILENCE: Duration = Duration::from_secs(15);
const CALLS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Error {
    Closed,
    Timeout,
    Busy,
    Invalid,
    Refused(String),
    Version,
    Replay,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Closed => "The connection closed. Check whether the request took effect.",
            Self::Timeout => "The reply did not arrive in time. Check whether the request took effect.",
            Self::Busy => "The other computer has too many requests.",
            Self::Invalid => "A message was invalid or too large.",
            Self::Refused(message) => message,
            Self::Version => "The two computers need the same version of the runner.",
            Self::Replay => "Both computers must be in replay mode or both in normal mode.",
        })
    }
}

impl std::error::Error for Error {}

type Reply = Result<(Value, Option<Vec<u8>>), Error>;
type Handler = dyn Fn(&Peer, &str, Value, &mut Option<Vec<u8>>) -> Result<Value, String> + Send + Sync;

#[derive(Clone)]
pub struct Peer(Arc<Session>);

struct Session {
    replay: bool,
    state: Mutex<State>,
}

struct State {
    transport: Option<Transport>,
    skew_ms: i64,
    last_pong: Instant,
    unanswered: VecDeque<i64>,
    next_id: u64,
    waiting: HashMap<u64, SyncSender<Reply>>,
}

struct Transport {
    outgoing: SyncSender<Frame>,
    stop: SyncSender<()>,
    interrupt: Box<dyn FnOnce() + Send>,
}

impl State {
    fn send(&self, frame: Frame) -> Result<(), Error> {
        self.transport.as_ref().ok_or(Error::Closed)?.outgoing.try_send(frame).map_err(|error| match error {
            TrySendError::Full(_) => Error::Busy,
            TrySendError::Disconnected(_) => Error::Closed,
        })
    }

    fn alive(&self) -> bool {
        self.transport.is_some() && self.last_pong.elapsed() < SILENCE
    }
}

impl Session {
    fn close(&self) {
        let transport = {
            let mut state = self.state.lock().unwrap();
            state.waiting.clear();
            state.transport.take()
        };
        if let Some(Transport { interrupt, stop, .. }) = transport {
            let _ = stop.try_send(());
            interrupt();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

impl Peer {
    /// Greet off the engine thread. `interrupt` must stop both streams even if the greeting fails.
    pub fn connect(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        replay: bool,
        handle: impl Fn(&Peer, &str, Value) -> Result<Value, String> + Send + Sync + 'static,
        interrupt: impl FnOnce() + Send + 'static,
    ) -> Result<Self, Error> {
        io::start(
            reader,
            writer,
            replay,
            Arc::new(move |peer, method, body, block| {
                if block.is_some() {
                    return Err("Unexpected attachment.".into());
                }
                handle(peer, method, body)
            }),
            Box::new(interrupt),
            SILENCE,
        )
    }

    /// The helper accepts this connection on the separate listener in its bridge folder.
    pub fn accept(
        connection: Connection,
        replay: bool,
        handle: impl Fn(&Peer, &str, Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let (reader, writer, close) = connection.split().map_err(|_| Error::Closed)?;
        Self::connect(reader, writer, replay, handle, close)
    }

    /// Only the endpoint that owns transfer tokens can read or return a file block.
    pub fn accept_blocks(
        connection: Connection,
        replay: bool,
        handle: impl Fn(&Peer, &str, Value, &mut Option<Vec<u8>>) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        let (reader, writer, close) = connection.split().map_err(|_| Error::Closed)?;
        io::start(reader, writer, replay, Arc::new(handle), Box::new(close), SILENCE)
    }

    pub fn close(&self) {
        self.0.close();
    }

    pub fn alive(&self) -> bool {
        self.0.state.lock().unwrap().alive()
    }

    /// Remote clock minus our clock. Subtract this from timestamps reported by the other side.
    pub fn skew_ms(&self) -> i64 {
        self.0.state.lock().unwrap().skew_ms
    }

    pub fn replay(&self) -> bool {
        self.0.replay
    }

    pub fn call(&self, method: &str, body: Value, timeout: Duration) -> Result<Value, String> {
        self.call_checked(method, body, timeout).map_err(|error| error.to_string())
    }

    /// A timeout or disconnect may follow an already completed change. Never resend it here.
    pub fn call_checked(&self, method: &str, body: Value, timeout: Duration) -> Result<Value, Error> {
        self.begin(method, body, None, timeout)?.value()
    }

    pub(crate) fn begin(
        &self,
        method: &str,
        body: Value,
        block: Option<Vec<u8>>,
        timeout: Duration,
    ) -> Result<Pending, Error> {
        let start = Instant::now();
        if timeout.is_zero() {
            return Err(Error::Timeout);
        }
        let millis = i64::try_from(timeout.as_millis()).map_err(|_| Error::Invalid)?;
        let deadline = now_ms().checked_add(millis).ok_or(Error::Invalid)?;
        let (answer, reply) = mpsc::sync_channel(1);
        let id = {
            let mut state = self.0.state.lock().unwrap();
            if !state.alive() {
                return Err(Error::Closed);
            }
            if state.waiting.len() == CALLS {
                return Err(Error::Busy);
            }
            let id = state.next_id;
            state.next_id = id.checked_add(1).ok_or(Error::Invalid)?;
            state.send(Frame::Call { id, deadline, method: method.into(), body, block })?;
            state.waiting.insert(id, answer);
            id
        };
        Ok(Pending { peer: self.clone(), id, start, timeout, reply })
    }

    #[cfg(test)]
    pub fn pair(
        left: impl Fn(&Peer, &str, Value) -> Result<Value, String> + Send + Sync + 'static,
        right: impl Fn(&Peer, &str, Value) -> Result<Value, String> + Send + Sync + 'static,
    ) -> (Self, Self) {
        Self::pair_blocks(left, move |peer, method, body, _| right(peer, method, body))
    }

    #[cfg(test)]
    pub fn pair_blocks(
        left: impl Fn(&Peer, &str, Value) -> Result<Value, String> + Send + Sync + 'static,
        right: impl Fn(&Peer, &str, Value, &mut Option<Vec<u8>>) -> Result<Value, String> + Send + Sync + 'static,
    ) -> (Self, Self) {
        let folder = tempfile::tempdir().unwrap();
        let listener = comsolq_shared::connection::Listener::bind(folder.path()).unwrap();
        let incoming =
            std::thread::spawn(move || Self::accept_blocks(listener.accept().unwrap(), true, right).unwrap());
        let outgoing = Self::accept(Connection::open(folder.path()).unwrap(), true, left).unwrap();
        (outgoing, incoming.join().unwrap())
    }
}

/// Deadlines include time queued behind earlier requests. Dropping a pipeline
/// removes all remaining waiters, even when the caller fails locally.
pub(crate) struct Pending {
    peer: Peer,
    id: u64,
    reply: mpsc::Receiver<Reply>,
    start: Instant,
    timeout: Duration,
}

impl Pending {
    fn wait(&self) -> Reply {
        self.reply.recv_timeout(self.timeout.saturating_sub(self.start.elapsed())).map_err(|error| match error {
            RecvTimeoutError::Disconnected => Error::Closed,
            RecvTimeoutError::Timeout => Error::Timeout,
        })?
    }
    pub(crate) fn value(self) -> Result<Value, Error> {
        match self.wait()? {
            (value, None) => Ok(value),
            _ => Err(Error::Invalid),
        }
    }
    pub(crate) fn block(self) -> Result<Vec<u8>, Error> {
        match self.wait()? {
            (Value::Null, Some(data)) => Ok(data),
            _ => Err(Error::Invalid),
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.peer.0.state.lock().unwrap().waiting.remove(&self.id);
    }
}
