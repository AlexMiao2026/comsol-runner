use super::wire::{Frame, now_ms};
use super::{CALLS, Error, HEARTBEAT, Handler, Peer, Reply, SILENCE, Session, State, Transport};
use serde_json::Value;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

const HANDLERS: usize = 8;

pub(super) fn start(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    replay: bool,
    handle: Arc<Handler>,
    interrupt: Box<dyn FnOnce() + Send>,
    greeting_timeout: Duration,
) -> Result<Peer, Error> {
    let (outgoing, messages) = mpsc::sync_channel(CALLS + HANDLERS);
    let (stop, stopped) = mpsc::sync_channel(1);
    let (ready, greeting) = mpsc::sync_channel(1);
    let peer = Peer(Arc::new(Session {
        replay,
        state: Mutex::new(State {
            transport: Some(Transport { outgoing, stop, interrupt }),
            skew_ms: 0,
            last_pong: Instant::now(),
            unanswered: Default::default(),
            next_id: 1,
            waiting: Default::default(),
        }),
    }));
    peer.0.send(Frame::hello(replay))?;
    let writing = Arc::downgrade(&peer.0);
    thread::spawn(move || {
        write(output, messages, &writing);
        if let Some(session) = writing.upgrade() {
            session.close();
        }
    });
    let reading = Arc::downgrade(&peer.0);
    thread::spawn(move || {
        if let Err(error) = read(input, &reading, replay, &ready, handle) {
            let _ = ready.try_send(Err(error));
        }
        if let Some(session) = reading.upgrade() {
            session.close();
        }
    });

    match greeting.recv_timeout(greeting_timeout) {
        Ok(Ok(())) => {
            let watching = Arc::downgrade(&peer.0);
            thread::spawn(move || heartbeat(stopped, watching));
            Ok(peer)
        }
        result => {
            peer.close();
            Err(match result {
                Ok(Err(error)) => error,
                Err(RecvTimeoutError::Timeout) => Error::Timeout,
                _ => Error::Closed,
            })
        }
    }
}

impl Session {
    fn send(&self, frame: Frame) -> Result<(), Error> {
        self.state.lock().unwrap().send(frame)
    }

    fn answer(&self, id: u64, result: Reply) {
        if let Some(answer) = self.state.lock().unwrap().waiting.remove(&id) {
            let _ = answer.try_send(result);
        }
    }

    fn ping(&self) -> Result<Duration, Error> {
        let mut state = self.state.lock().unwrap();
        let remaining = SILENCE.saturating_sub(state.last_pong.elapsed());
        if remaining.is_zero() || state.unanswered.len() >= (SILENCE.as_secs() / HEARTBEAT.as_secs()) as usize {
            return Err(Error::Timeout);
        }
        let sent = now_ms();
        state.send(Frame::Ping { sent })?;
        state.unanswered.push_back(sent);
        Ok(HEARTBEAT.min(remaining))
    }

    pub(super) fn tick(&self) -> Option<Duration> {
        let delay = self.ping().ok();
        if delay.is_none() {
            self.close();
        }
        delay
    }
}

// The writer itself may be stuck in a pipe. A deadline on its queue alone cannot stop it.
fn heartbeat(stop: Receiver<()>, session: Weak<Session>) {
    let mut delay = HEARTBEAT;
    while let Err(RecvTimeoutError::Timeout) = stop.recv_timeout(delay) {
        let Some(session) = session.upgrade() else { break };
        let Some(next) = session.tick() else { break };
        delay = next;
    }
}

fn write(mut output: impl Write, messages: Receiver<Frame>, session: &Weak<Session>) {
    let mut bytes = Vec::new();
    for frame in messages {
        let Some(session) = session.upgrade() else { break };
        if frame.encode(&mut bytes).is_err() {
            match frame {
                Frame::Call { id, .. } => {
                    session.answer(id, Err(Error::Invalid));
                    continue;
                }
                Frame::Reply { id, .. } => {
                    if (Frame::Reply { id, result: Err(Error::Invalid), block: None }).encode(&mut bytes).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
        {
            let state = session.state.lock().unwrap();
            if state.transport.is_none() {
                break;
            }
            if let Frame::Call { id, deadline, .. } = frame
                && (deadline <= now_ms() || !state.waiting.contains_key(&id))
            {
                continue;
            }
        }
        drop(session);
        if output.write_all(&bytes).and_then(|()| output.flush()).is_err() {
            break;
        }
    }
}

fn read(
    input: impl Read,
    session: &Weak<Session>,
    replay: bool,
    ready: &SyncSender<Result<(), Error>>,
    handle: Arc<Handler>,
) -> Result<(), Error> {
    let mut input = BufReader::new(input);
    let mut bytes = Vec::new();
    Frame::read(&mut input, &mut bytes)?.check(replay)?;
    // Measure a round trip after startup. Time spent starting SSH would bias the clock difference.
    session.upgrade().ok_or(Error::Closed)?.ping()?;
    let mut workers = None;
    // A transfer can have several outstanding writes. Preserve wire order on
    // a single worker without blocking the reader, heartbeats or other RPCs.
    let mut writes = Pool::new(1);
    let mut last_id = 0;
    loop {
        let frame = Frame::read(&mut input, &mut bytes)?;
        let link = session.upgrade().ok_or(Error::Closed)?;
        match frame {
            Frame::Ping { sent } => link.send(Frame::Pong { sent, clock: now_ms() })?,
            Frame::Pong { sent, clock } => {
                let mut state = link.state.lock().unwrap();
                if !state.alive() || state.unanswered.pop_front() != Some(sent) {
                    return Err(Error::Invalid);
                }
                state.last_pong = Instant::now();
                if workers.is_none() {
                    state.skew_ms = clock.saturating_sub(sent.midpoint(now_ms()));
                    drop(state);
                    workers = Some(Pool::new(HANDLERS));
                    ready.try_send(Ok(())).map_err(|_| Error::Closed)?;
                }
            }
            Frame::Reply { id, result, block } if workers.is_some() => {
                link.answer(id, result.map(|value| (value, block)))
            }
            Frame::Call { id, deadline, method, body, block } if id > last_id => {
                let pool = workers.as_mut().ok_or(Error::Invalid)?;
                let pool = if method == "transfer.write" { &mut writes } else { pool };
                last_id = id;
                let deadline = deadline.saturating_sub(link.state.lock().unwrap().skew_ms);
                match pool.send(session, &handle, Job { id, deadline, method, body, block }) {
                    Err(Error::Busy) => link.send(Frame::Reply { id, result: Err(Error::Busy), block: None })?,
                    Err(error) => return Err(error),
                    Ok(()) => {}
                }
            }
            // Duplicate or out-of-order calls are never run a second time.
            _ => return Err(Error::Invalid),
        }
    }
}

struct Job {
    id: u64,
    deadline: i64,
    method: String,
    body: Value,
    block: Option<Vec<u8>>,
}

// Task links normally have one caller. Grow the pool only for concurrent requests.
struct Pool {
    jobs: SyncSender<Job>,
    incoming: Arc<Mutex<Receiver<Job>>>,
    pending: Arc<AtomicUsize>,
    threads: usize,
    limit: usize,
}

impl Pool {
    fn new(limit: usize) -> Self {
        let (jobs, incoming) = mpsc::sync_channel(HANDLERS);
        Self { jobs, incoming: Arc::new(Mutex::new(incoming)), pending: Arc::default(), threads: 0, limit }
    }

    fn send(&mut self, session: &Weak<Session>, handle: &Arc<Handler>, job: Job) -> Result<(), Error> {
        let count = self.pending.fetch_add(1, Ordering::Relaxed) + 1;
        if self.threads < self.limit && count > self.threads {
            self.start(session, handle);
        }
        self.jobs.try_send(job).map_err(|error| {
            self.pending.fetch_sub(1, Ordering::Relaxed);
            match error {
                TrySendError::Full(_) => Error::Busy,
                TrySendError::Disconnected(_) => Error::Closed,
            }
        })
    }

    fn start(&mut self, session: &Weak<Session>, handle: &Arc<Handler>) {
        self.threads += 1;
        let incoming = self.incoming.clone();
        let pending = self.pending.clone();
        let handle = Arc::clone(handle);
        let session = session.clone();
        thread::spawn(move || {
            loop {
                let next = incoming.lock().unwrap().recv();
                let Ok(Job { id, deadline, method, body, mut block }) = next else { break };
                let Some(link) = session.upgrade() else { break };
                let peer = Peer(link);
                if !peer.alive() {
                    break;
                }
                let result = if deadline <= now_ms() {
                    Err(Error::Timeout)
                } else {
                    handle(&peer, &method, body, &mut block).map_err(Error::Refused)
                };
                pending.fetch_sub(1, Ordering::Relaxed);
                let block = if result.is_ok() && method == "transfer.read" { block } else { None };
                if peer.0.send(Frame::Reply { id, result, block }).is_err() {
                    peer.close();
                    break;
                }
            }
        });
    }
}
