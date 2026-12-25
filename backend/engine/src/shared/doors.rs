//! The way in. Every connection has a thread, and what comes in goes to the engine one after the other.

use comsolq_shared::connection::{Connection, Listener};
use comsolq_shared::{Answer, Call, Request};
use std::io;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::Duration;

pub enum Order<T> {
    Ask {
        call: Call,
        origin: Option<crate::gateway::Origin>,
        answer: Sender<Answer>,
    },
    /// Wants every new state.
    Watch {
        states: SyncSender<Answer>,
    },
    /// Work outside the engine finished. The engine decides what to save.
    Finished(Box<T>),
    Remote(Box<crate::bridge::Update>),
}

pub fn open<T: Send + 'static>(listener: Listener) -> (Sender<Order<T>>, Receiver<Order<T>>) {
    let (orders, inbox) = mpsc::channel();
    let updates = orders.clone();
    thread::spawn(move || {
        loop {
            let connection = accept(&listener);
            let orders = orders.clone();
            // An error only means that the other side is gone.
            thread::spawn(move || serve(connection, &orders));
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

fn serve<T>(mut connection: Connection, orders: &Sender<Order<T>>) -> io::Result<()> {
    while let Some(call) = connection.receive::<Call>()? {
        if matches!(call.request, Request::Watch | Request::Notify) {
            let (states, news) = mpsc::sync_channel(1);
            if orders.send(Order::Watch { states }).is_err() {
                break;
            }
            for state in news {
                connection.send(if call.request == Request::Notify { &Answer::Notice } else { &state })?;
            }
            break;
        }
        let (answer, reply) = mpsc::channel();
        if orders.send(Order::Ask { call, answer, origin: None }).is_err() {
            break;
        }
        match reply.recv() {
            Ok(answer) => connection.send(&answer)?,
            Err(_) => break,
        }
    }
    Ok(())
}
