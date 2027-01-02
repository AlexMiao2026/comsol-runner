//! One thread per connection feeds a single engine queue.

use super::preparation::Snapshots;
use crate::gateway::{self, Intake};
use comsolq_shared::connection::{Connection, Listener};
use comsolq_shared::{Answer, Call, Request};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::Duration;

pub enum Order<T> {
    Ask {
        call: Call,
        intake: Intake,
        answer: Sender<Answer>,
    },
    Watch {
        states: SyncSender<Answer>,
    },
    Notify {
        states: SyncSender<Answer>,
    },
    /// Work outside the engine finished. The engine decides what to save.
    Finished(Box<T>),
    Remote(Box<crate::bridge::Update>),
}

pub fn open<T: Send + 'static, G>(
    listener: Listener,
    admit: impl Fn(&Request) -> super::Result<G> + Clone + Send + 'static,
) -> (Sender<Order<T>>, Receiver<Order<T>>) {
    let (orders, inbox) = mpsc::channel();
    let updates = orders.clone();
    let snapshots = Arc::new(Snapshots::default());
    thread::spawn(move || {
        loop {
            let connection = accept(&listener);
            let orders = orders.clone();
            let snapshots = snapshots.clone();
            let admit = admit.clone();
            // An error only means that the other side is gone.
            thread::spawn(move || serve(connection, &orders, &snapshots, admit));
        }
    });
    (updates, inbox)
}

// A connecting client can disappear before reading the greeting. Keep the listener.
pub fn accept(listener: &Listener) -> Connection {
    loop {
        match listener.accept() {
            Ok(connection) => return connection,
            Err(_) => thread::park_timeout(Duration::from_millis(100)),
        }
    }
}

fn serve<T, G>(
    mut connection: Connection,
    orders: &Sender<Order<T>>,
    snapshots: &Snapshots,
    admit: impl Fn(&Request) -> super::Result<G>,
) -> io::Result<()> {
    while let Some(mut call) = connection.receive::<Call>()? {
        if matches!(call.request, Request::Watch | Request::Notify) {
            let (states, news) = mpsc::sync_channel(1);
            let order =
                if call.request == Request::Notify { Order::Notify { states } } else { Order::Watch { states } };
            if orders.send(order).is_err() {
                break;
            }
            for state in news {
                connection.send(if call.request == Request::Notify { &Answer::Notice } else { &state })?;
            }
            break;
        }
        // Copy here, before either queue can delay the read, without blocking status or pause.
        let captured = (|| -> super::Result<_> {
            // The helper must report busy from the start of the copy until the reply.
            let command = admit(&call.request)?;
            let slot = gateway::needs_snapshot(&call).then(|| snapshots.reserve()).transpose()?;
            Ok((command, slot, gateway::capture(&mut call)?))
        })();
        let (_command, _slot, intake) = match captured {
            Ok(parts) => parts,
            Err(error) => {
                connection.send(&Answer::refused(error.to_string()))?;
                continue;
            }
        };
        let (answer, reply) = mpsc::channel();
        if orders.send(Order::Ask { call, answer, intake }).is_err() {
            break;
        }
        match reply.recv() {
            Ok(answer) => connection.send(&answer)?,
            Err(_) => break,
        }
    }
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_file_command_stays_active_through_capture_and_refusal() -> super::Result<()> {
    use comsolq_shared::work::{self, Action, Context, Measure};
    use std::fs;

    comsolq_engine::runs::command::required_replay_home()?;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let model = root.join("plate.mph");
    let listener = Listener::bind(temp.path())?;
    let active = Arc::new(());
    let token = active.clone();
    let (orders, inbox) = mpsc::channel::<Order<()>>();
    let file = model.clone();
    let server = thread::spawn(move || {
        serve(listener.accept()?, &orders, &Snapshots::default(), |_| {
            // The file only exists after admission. Copying it any earlier must fail.
            fs::write(&file, "original")?;
            Ok(token.clone())
        })
    });
    let mut socket = Connection::open(temp.path())?;
    let context = Context { project: root.display().to_string(), ..Context::owner() };
    let action = Action::Measure(Measure::File { file: model.display().to_string(), params: vec![], study: None });
    socket.send(&Call { who: "test".into(), command: None, request: work::Request { context, action }.into() })?;
    let Order::Ask { intake, answer, .. } = inbox.recv_timeout(Duration::from_secs(5))? else {
        panic!("Expected a command")
    };
    assert_eq!(Arc::strong_count(&active), 3);
    fs::remove_file(model)?;
    let copy = intake.snapshot.as_ref().unwrap().root().join("input/plate.mph");
    assert_eq!(fs::read_to_string(&copy)?, "original");
    drop(intake);
    answer.send(Answer::refused("Full."))?;
    assert!(matches!(socket.receive::<Answer>()?, Some(Answer::Refused { .. })));
    // Keep the client connected to prove the reservation ends with the reply.
    // Closing the watch on the server also avoids a client reset on Windows.
    socket.send(&Call { who: "test".into(), command: None, request: Request::Watch })?;
    let Order::Watch { states } = inbox.recv_timeout(Duration::from_secs(5))? else {
        panic!("Expected a subscription")
    };
    assert_eq!(Arc::strong_count(&active), 2);
    drop(states);
    server.join().unwrap()?;
    assert!(!copy.exists());
    assert_eq!(Arc::strong_count(&active), 1);
    Ok(())
}
