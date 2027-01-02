use super::*;
use comsolq_shared::connection::{BRIDGE_LIMIT, Listener};
use serde_json::json;
use std::io::{BufReader, Cursor};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

fn echo(_: &Peer, _: &str, value: Value) -> Result<Value, String> {
    Ok(value)
}

#[test]
fn both_ends_can_call_including_inside_a_handler() {
    let (left, right) = Peer::pair(echo, |peer, method, value| {
        if method != "callback" {
            return Err("Unknown method.".into());
        }
        peer.call("echo", value, HEARTBEAT)
    });
    assert!(left.alive() && right.alive() && left.replay() && right.replay());
    assert!(left.skew_ms().abs() < 1_000);
    assert_eq!(left.call("callback", json!("one\ntwo"), HEARTBEAT).unwrap(), json!("one\ntwo"));
    assert_eq!(right.call("echo", json!(2), HEARTBEAT).unwrap(), json!(2));
    assert_eq!(left.call_checked("other", Value::Null, HEARTBEAT), Err(Error::Refused("Unknown method.".into())));
}

#[test]
fn stale_heartbeats_interrupt_the_connection() {
    let (left, right) = Peer::pair(echo, echo);
    assert_eq!(left.0.tick(), Some(Duration::from_secs(5)));
    assert_eq!(left.call("echo", json!(1), HEARTBEAT).unwrap(), json!(1));
    assert!(left.0.state.lock().unwrap().unanswered.is_empty());
    left.0.state.lock().unwrap().last_pong = Instant::now() - Duration::from_secs(15);
    assert!(!left.alive());
    assert_eq!(left.0.tick(), None);
    assert!(left.0.state.lock().unwrap().transport.is_none());
    assert_eq!(right.call_checked("echo", Value::Null, HEARTBEAT), Err(Error::Closed));
}

#[test]
fn an_unsolicited_heartbeat_reply_cannot_extend_a_session() {
    let (left, right) = Peer::pair(echo, echo);
    right.0.state.lock().unwrap().send(Frame::Pong { sent: 1, clock: 2 }).unwrap();
    assert_eq!(left.call_checked("echo", Value::Null, HEARTBEAT), Err(Error::Closed));
    assert!(!left.alive());
}

#[test]
fn late_replies_never_answer_another_request_or_repeat_a_change() {
    let (entered, waiting) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let (left, _right) = Peer::pair(echo, move |_, method, value| {
        if method == "change" {
            count.fetch_add(1, Ordering::SeqCst);
            entered.send(()).unwrap();
            blocked.lock().unwrap().recv_timeout(HEARTBEAT).unwrap();
        }
        Ok(value)
    });
    let caller = left.clone();
    let change = thread::spawn(move || caller.call_checked("change", json!(1), Duration::from_millis(250)));
    waiting.recv_timeout(HEARTBEAT).unwrap();
    assert_eq!(left.call("echo", json!(2), HEARTBEAT).unwrap(), json!(2));
    assert_eq!(change.join().unwrap(), Err(Error::Timeout));
    release.send(()).unwrap();
    assert_eq!(left.call("echo", json!(3), HEARTBEAT).unwrap(), json!(3));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn disconnect_wakes_all_waiters_while_handlers_are_busy() {
    let (entered, waiting) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let (left, right) = Peer::pair(echo, move |_, _, value| {
        entered.send(()).unwrap();
        let _ = blocked.lock().unwrap().recv_timeout(HEARTBEAT);
        Ok(value)
    });
    let (done, replies) = mpsc::channel();
    for id in 0..3 {
        let peer = left.clone();
        let done = done.clone();
        thread::spawn(move || done.send(peer.call_checked("hold", json!(id), SILENCE)));
    }
    for _ in 0..3 {
        waiting.recv_timeout(HEARTBEAT).unwrap();
    }
    right.close();
    for _ in 0..3 {
        assert_eq!(replies.recv_timeout(HEARTBEAT).unwrap(), Err(Error::Closed));
    }
    assert!(!left.alive());
    drop(release);
}

#[test]
fn bad_greetings_interrupt_the_transport_before_any_request_runs() {
    let mut version = Frame::hello(true);
    if let Frame::Hello { version, .. } = &mut version {
        *version += 1;
    }
    for (frame, error) in
        [(version, Error::Version), (Frame::hello(false), Error::Replay), (Frame::Ping { sent: 1 }, Error::Invalid)]
    {
        let mut bytes = Vec::new();
        frame.encode(&mut bytes).unwrap();
        let (closed, interrupted) = mpsc::channel();
        let result = Peer::connect(Cursor::new(bytes), std::io::sink(), true, echo, move || closed.send(()).unwrap());
        assert_eq!(result.err(), Some(error));
        interrupted.recv_timeout(HEARTBEAT).unwrap();
    }
}

#[test]
fn missing_greeting_is_timed_out_even_with_a_blocked_reader() {
    let (input, writer) = std::io::pipe().unwrap();
    let (closed, interrupted) = mpsc::channel();
    let result = io::start(
        input,
        std::io::sink(),
        true,
        Arc::new(|p, m, v, _| echo(p, m, v)),
        Box::new(move || {
            drop(writer);
            closed.send(()).unwrap();
        }),
        Duration::from_millis(40),
    );
    assert_eq!(result.err(), Some(Error::Timeout));
    interrupted.recv_timeout(HEARTBEAT).unwrap();
}

#[test]
fn oversized_request_and_reply_do_not_break_framing() {
    let (left, _right) = Peer::pair(echo, |_, method, value| {
        if method == "large" {
            return Ok(Value::String("x".repeat(BRIDGE_LIMIT)));
        }
        Ok(value)
    });
    let large = Value::String("x".repeat(BRIDGE_LIMIT));
    assert_eq!(left.call_checked("echo", large, HEARTBEAT), Err(Error::Invalid));
    assert_eq!(left.call_checked("large", Value::Null, HEARTBEAT), Err(Error::Invalid));
    assert_eq!(left.call("echo", json!(3), HEARTBEAT).unwrap(), json!(3));
}

fn send_frame(writer: &mut impl Write, frame: Frame) {
    let mut bytes = Vec::new();
    frame.encode(&mut bytes).unwrap();
    writer.write_all(&bytes).unwrap();
}

#[test]
fn stale_or_repeated_changes_cannot_run() {
    let folder = tempfile::tempdir().unwrap();
    let listener = Listener::bind(folder.path()).unwrap();
    let (called, changes) = mpsc::channel();
    let incoming = thread::spawn(move || {
        Peer::accept(listener.accept().unwrap(), true, move |_, _, body| {
            called.send(body.clone()).unwrap();
            Ok(body)
        })
        .unwrap()
    });
    let connection = Connection::open(folder.path()).unwrap();
    connection.wait_at_most(Some(HEARTBEAT)).unwrap();
    let (reader, mut writer, _close) = connection.split().unwrap();
    let mut reader = BufReader::new(reader);
    let mut bytes = Vec::new();
    send_frame(&mut writer, Frame::hello(true));
    Frame::read(&mut reader, &mut bytes).unwrap().check(true).unwrap();
    let Frame::Ping { sent } = Frame::read(&mut reader, &mut bytes).unwrap() else { panic!() };
    let clock = now_ms() + 20_000;
    send_frame(&mut writer, Frame::Pong { sent, clock });
    let server = incoming.join().unwrap();
    assert!((server.skew_ms() - 20_000).abs() < 1_000);
    let change = |id, deadline| Frame::Call { id, deadline, method: "change".into(), body: json!(id), block: None };
    send_frame(&mut writer, change(1, clock - 2_000));
    assert!(matches!(
        Frame::read(&mut reader, &mut bytes),
        Ok(Frame::Reply { id: 1, result: Err(Error::Timeout), .. })
    ));
    send_frame(&mut writer, change(2, clock + 5_000));
    assert!(matches!(Frame::read(&mut reader, &mut bytes), Ok(Frame::Reply { id: 2, result: Ok(_), .. })));
    send_frame(&mut writer, change(2, clock + 5_000));
    assert!(matches!(Frame::read(&mut reader, &mut bytes), Err(Error::Closed)));
    assert!(!server.alive());
    assert_eq!(changes.try_iter().collect::<Vec<_>>(), vec![json!(2)]);
}
