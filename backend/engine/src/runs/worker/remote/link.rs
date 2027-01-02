//! The management peer advertises capacity. Each attempt owns a separate transport.
use crate::relay::Peer;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

type Dial = dyn Fn(&Peer, &str) -> Result<Peer, String> + Send + Sync;

#[derive(Default)]
struct Routes {
    manager: Option<Peer>,
    dial: Option<Arc<Dial>>,
    tasks: HashMap<String, Peer>,
}

#[derive(Clone, Default)]
pub struct Link(Arc<(Mutex<Routes>, Condvar)>);

pub(super) struct Task<'a> {
    pub peer: Peer,
    link: &'a Link,
    key: &'a str,
}

impl Drop for Task<'_> {
    fn drop(&mut self) {
        self.link.0.0.lock().unwrap().tasks.remove(self.key);
    }
}

impl Link {
    pub fn configure(&self, dial: impl Fn(&Peer, &str) -> Result<Peer, String> + Send + Sync + 'static) {
        self.0.0.lock().unwrap().dial = Some(Arc::new(dial));
    }

    pub fn set(&self, peer: Option<Peer>) {
        self.0.0.lock().unwrap().manager = peer;
        self.0.1.notify_all();
    }

    pub fn peer(&self) -> Option<Peer> {
        self.0.0.lock().unwrap().manager.clone().filter(Peer::alive)
    }

    // Only registration changes and shutdown revoke the whole set. A missed
    // resource sample must not interrupt active transfers or worker journals.
    pub fn revoke(&self) {
        let routes = std::mem::take(&mut *self.0.0.lock().unwrap());
        for peer in routes.tasks.into_values().chain(routes.manager) {
            peer.close();
        }
    }

    pub(super) fn open<'a>(&'a self, key: &'a str) -> Result<Option<Task<'a>>, String> {
        let (lock, change) = &*self.0;
        let (manager, dial) = {
            let (routes, _) = change
                .wait_timeout_while(lock.lock().unwrap(), Duration::from_secs(1), |r| {
                    !r.manager.as_ref().is_some_and(Peer::alive)
                })
                .unwrap();
            let Some(manager) = routes.manager.clone().filter(Peer::alive) else { return Ok(None) };
            (manager, routes.dial.clone().ok_or("No worker transport for this helper.")?)
        };
        // A handshake can take seconds. Never hold the shared lock while dialing.
        let peer = dial(&manager, key)?;
        let mut routes = lock.lock().unwrap();
        if routes.dial.as_ref().is_none_or(|d| !Arc::ptr_eq(&dial, d)) {
            drop(routes);
            peer.close();
            return Ok(None);
        }
        if routes.tasks.contains_key(key) {
            return Err("This attempt already has a reader.".into());
        }
        routes.tasks.insert(key.into(), peer.clone());
        Ok(Some(Task { peer, link: self, key }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn a_manager_outage_and_one_broken_task_leave_the_other_task_connected() {
        let link = Link::default();
        let (manager, control) = Peer::pair(|_, _, _| unreachable!(), |_, _, _| Ok(json!("manager")));
        link.set(Some(manager.clone()));
        let endpoints = Arc::new(Mutex::new(Vec::new()));
        let keep = endpoints.clone();
        link.configure(move |_, key| {
            let name = key.to_owned();
            let (task, helper) = Peer::pair(|_, _, _| unreachable!(), move |_, _, _| Ok(json!(name)));
            keep.lock().unwrap().push(helper);
            Ok(task)
        });
        let check = |peer: &Peer| peer.call("name", Value::Null, Duration::from_secs(3)).unwrap();
        let first = link.open("first").unwrap().unwrap();
        let second = link.open("second").unwrap().unwrap();
        assert_eq!(check(&manager), "manager");
        assert_eq!(check(&first.peer), "first");
        assert_eq!(check(&second.peer), "second");
        first.peer.close();
        drop(first);
        assert_eq!(check(&second.peer), "second");
        let replacement = link.open("first").unwrap().unwrap();
        assert_eq!(endpoints.lock().unwrap().len(), 3);
        manager.close();
        control.close();
        link.set(None);
        assert_eq!(check(&second.peer), "second");
        assert_eq!(check(&replacement.peer), "first");
        link.revoke();
        assert!(!second.peer.alive() && !replacement.peer.alive());
    }
}
