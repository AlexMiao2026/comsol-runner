//! A package list can be large. Publish it once per connection and again only when it changes.

use comsolq_shared::State;
use comsolq_shared::python::PythonEnvironment;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Environments = Arc<Vec<PythonEnvironment>>;

#[derive(Default)]
pub struct Advertisement(Option<Environments>);

impl Advertisement {
    pub fn update(&mut self, current: Environments) -> Option<Vec<PythonEnvironment>> {
        if self.0.as_ref().is_some_and(|old| Arc::ptr_eq(old, &current)) {
            return None;
        }
        let snapshot = current.as_ref().clone();
        self.0 = Some(current);
        Some(snapshot)
    }
}

#[derive(Default)]
pub struct Inventory(BTreeMap<String, Advertisement>);

impl Inventory {
    /// Account for expired readings and closed links before advertising helper capacity.
    pub fn refresh(&mut self, state: &mut State, remote: impl Fn(&str) -> Option<Environments>) {
        let mut previous = std::mem::take(&mut self.0);
        for machine in state.machines.iter().filter(|m| m.online) {
            let current = if machine.address.is_none() {
                comsolq_engine::runs::python::cached_environments()
            } else {
                let Some(current) = remote(&machine.id) else { continue };
                current
            };
            let mut advertised = previous.remove(&machine.id).unwrap_or_default();
            if let Some(list) = advertised.update(current) {
                state.python_environments.insert(machine.id.clone(), list);
            }
            self.0.insert(machine.id.clone(), advertised);
        }
        for id in previous.keys() {
            state.python_environments.remove(id);
        }
    }
}
