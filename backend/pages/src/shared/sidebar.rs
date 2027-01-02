//! Computer links shared across pages.
use super::System;
use comsolq_shared::State;
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Sidebar {
    pub computers: Vec<SideComputer>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SideComputer {
    pub id: String,
    pub name: String,
    pub system: System,
    pub connection: String,
    pub online: bool,
}

impl Sidebar {
    pub fn from_state(state: &State) -> Self {
        let computers = state
            .machines
            .iter()
            .map(|m| SideComputer {
                id: m.id.clone(),
                name: m.name.clone(),
                system: System::of(&m.system),
                connection: if !m.online {
                    "Offline"
                } else if m.address.is_some() {
                    "SSH"
                } else {
                    "Local"
                }
                .into(),
                online: m.online,
            })
            .collect();
        Self { computers }
    }
}
