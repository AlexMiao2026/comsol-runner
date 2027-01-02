use super::*;
use comsolq_engine::relay::Error;
use comsolq_shared::connection::{Connection as Socket, Listener};
use comsolq_shared::work::{self, Action, Context};

fn connect(access: Access<()>) -> Result<(Peer, Peer)> {
    connect_with(move |p, m, b| access.handle(p, m, b), |_, _, _| panic!("Unexpected call"))
}

fn connect_with(
    handle: impl Fn(&Peer, &str, Value) -> Reply<Value> + Send + Sync + 'static,
    helper: impl Fn(&Peer, &str, Value) -> Reply<Value> + Send + Sync + 'static,
) -> Result<(Peer, Peer)> {
    let folder = tempfile::tempdir()?;
    let listener = Listener::bind(folder.path())?;
    let queue = thread::spawn(move || Peer::accept(listener.accept().unwrap(), true, handle));
    let client = Peer::accept(Socket::open(folder.path())?, true, helper)?;
    Ok((client, queue.join().unwrap()?))
}

fn registered_queue() -> (Access<()>, Receiver<Order<()>>) {
    let (orders, inbox) = mpsc::channel();
    let access = Access {
        machine: "lab".into(),
        orders,
        allowed: Arc::new(AtomicBool::new(true)),
        verified: Arc::new(Mutex::new(true)),
        watcher: Mutex::default(),
    };
    (access, inbox)
}

fn wait() -> Value {
    let action = Action::Wait { jobs: vec!["J1".into()], wake: false };
    let request = work::Request { action, context: Context::owner() };
    let call = Call { who: "test".into(), command: None, request: request.into() };
    json!({"call":call, "ticket":"test", "inputs":null})
}

#[test]
fn python_reports_follow_the_verified_connection_and_keep_their_receipt_time() -> Result<()> {
    let (access, _inbox) = registered_queue();
    let mut hub = Hub::<()>::new(access.orders.clone())?;
    let (client, peer) = connect(access)?;
    let target = || {
        Arc::new(Target {
            id: "lab".into(),
            address: "lab".into(),
            pin: Pin { id: "a".repeat(32), folder: "/jobs".into(), replay: true },
            comsol: String::new(),
        })
    };
    let registered = target();
    let link = Link::default();
    link.set(Some(peer.clone()));
    let slot = Slot {
        target: registered.clone(),
        allowed: Arc::new(AtomicBool::new(true)),
        stop: mpsc::channel().0,
        link,
        last: None,
        core_groups: Vec::new(),
        python: None,
        connecting: false,
    };
    hub.slots.insert("lab".into(), slot);
    let db = crate::shared::database::for_test();
    let folder = tempfile::tempdir()?;
    let log = crate::shared::log::Log::of(folder.path());
    let usage = |target, environments: Value| -> Result<Update> {
        let report = Report::read(json!({
            "usage": {"cores":0.0,"memory":0.0}, "disk":10.0, "total":20.0,
            "python_environments": environments,
        }))?;
        Ok(Update { target, received_at: 1234, event: Event::Usage(report) })
    };
    let list = json!([{"name":"science","version":"3.13","platform":"linux","packages":{}}]);
    hub.observe(&db, usage(target(), list.clone())?, &log)?;
    assert!(hub.python_environments("lab").is_none());
    hub.observe(&db, usage(registered.clone(), list)?, &log)?;
    assert_eq!(hub.slots["lab"].last.unwrap().0, 1234);
    assert_eq!(hub.python_environments("lab").unwrap()[0].name, "science");
    hub.observe(&db, usage(registered.clone(), Value::Null)?, &log)?;
    assert_eq!(hub.python_environments("lab").unwrap()[0].name, "science");
    hub.observe(&db, usage(registered, json!([]))?, &log)?;
    assert!(hub.python_environments("lab").unwrap().is_empty());
    peer.close();
    assert!(hub.python_environments("lab").is_none());
    client.close();
    Ok(())
}

#[test]
fn reverse_requests_wait_for_approval_and_stop_on_revocation() -> Result<()> {
    let (access, inbox) = registered_queue();
    let verified = access.verified.clone();
    *verified.lock().unwrap() = false;
    let allowed = access.allowed.clone();
    let pin = Pin { id: "a".repeat(32), folder: "/jobs".into(), replay: true };
    let target = Target { id: "lab".into(), address: "lab".into(), pin: pin.clone(), comsol: String::new() };
    let (stop, cancel) = mpsc::channel();
    let supervisor = Supervisor {
        target: Arc::new(target),
        owner: [1; 32],
        orders: access.orders.clone(),
        allowed: allowed.clone(),
        cancel,
    };
    let (started, watching) = mpsc::channel();
    let handle = move |peer: &Peer, method: &str, body: Value| {
        if method == "queue.watch" {
            started.send(()).unwrap();
        }
        access.handle(peer, method, body)
    };
    let (client, queue) = connect_with(handle, move |_, method, _| match method {
        "helper.info" => Ok(json!({
            "pin":pin,
            "info":{"system":"macOS", "chip":"CPU", "cores":8, "memoryMb":8192,
                    "gpu":null, "folder":"/jobs", "comsol":"", "version":""}
        })),
        "helper.attach" => Ok(json!({"usage":{"cores":0.0,"memory":0.0},"disk":10.0,"total":20.0})),
        _ => panic!("Unexpected call"),
    })?;
    assert!(matches!(client.call_checked("gateway.ask", wait(), TIMEOUT), Err(Error::Refused(_))));
    let active = queue.clone();
    let registration = thread::spawn(move || supervisor.follow(&active, &verified).unwrap());
    let Order::Remote(update) = inbox.recv_timeout(TIMEOUT)? else { panic!() };
    let Event::Up(_, _, _, accepted) = update.event else { panic!() };
    let early = client.clone();
    let watch = thread::spawn(move || early.call_checked("queue.watch", json!(true), TIMEOUT));
    watching.recv_timeout(TIMEOUT)?;
    stop.send(())?;
    accepted.send(())?;
    registration.join().unwrap();
    let Order::Watch { states } = inbox.recv_timeout(TIMEOUT)? else { panic!() };
    states.send(Answer::State(Box::default()))?;
    assert_eq!(watch.join().unwrap()?, json!(Answer::State(Box::default())));
    let quit = Call { who: "test".into(), command: None, request: Request::Quit };
    assert!(matches!(client.call_checked("queue.ask", json!(quit), TIMEOUT), Err(Error::Refused(_))));
    for action in [
        Settings::Helper { machine: "lab".into(), connect: true },
        Settings::Helper { machine: "lab".into(), connect: false },
        Settings::QuitHelper { token: "x".into() },
    ] {
        let call = Call { who: "owner".into(), command: None, request: action.into() };
        assert!(matches!(client.call_checked("queue.ask", json!(call), TIMEOUT), Err(Error::Refused(_))));
    }
    let import = queue::Request::ImportTimeline { source: "Other".into(), timeline: Default::default() };
    let call = Call { who: "owner".into(), command: None, request: import.into() };
    assert!(matches!(client.call_checked("queue.ask", json!(call), TIMEOUT), Err(Error::Refused(_))));
    allowed.store(false, Ordering::Release);
    assert_eq!(client.call_checked("gateway.ask", wait(), TIMEOUT), Err(Error::Closed));
    assert!(inbox.try_recv().is_err());
    assert!(!queue.alive());
    Ok(())
}

#[test]
fn a_stopped_queue_disconnects_waits_and_watches() -> Result<()> {
    for (method, body) in [("gateway.ask", wait()), ("queue.watch", json!(true))] {
        let (access, inbox) = registered_queue();
        let (client, queue) = connect(access)?;
        drop(inbox);
        assert_eq!(client.call_checked(method, body, TIMEOUT), Err(Error::Closed));
        assert!(!queue.alive());
    }
    Ok(())
}

#[test]
fn a_refusal_is_delivered_but_losing_the_next_reply_disconnects() -> Result<()> {
    let (access, inbox) = registered_queue();
    let (client, queue) = connect(access)?;
    let actor = thread::spawn(move || {
        let Order::Ask { answer, .. } = inbox.recv_timeout(TIMEOUT).unwrap() else { panic!() };
        answer.send(Answer::refused("The queue stopped.")).unwrap();
        let Order::Ask { .. } = inbox.recv_timeout(TIMEOUT).unwrap() else { panic!() };
    });
    assert_eq!(client.call_checked("gateway.ask", wait(), TIMEOUT)?, json!(Answer::refused("The queue stopped.")));
    assert_eq!(client.call_checked("gateway.ask", wait(), TIMEOUT), Err(Error::Closed));
    actor.join().unwrap();
    assert!(!queue.alive());
    Ok(())
}

#[test]
fn losing_an_established_watch_disconnects_the_peer() -> Result<()> {
    let (access, inbox) = registered_queue();
    let (client, queue) = connect(access)?;
    let actor = thread::spawn(move || {
        let Order::Watch { states } = inbox.recv_timeout(TIMEOUT).unwrap() else { panic!() };
        states.send(Answer::State(Box::default())).unwrap();
    });
    assert_eq!(client.call_checked("queue.watch", json!(true), TIMEOUT)?, json!(Answer::State(Box::default())));
    actor.join().unwrap();
    assert_eq!(client.call_checked("queue.watch", json!(false), TIMEOUT), Err(Error::Closed));
    assert!(!queue.alive());
    Ok(())
}
