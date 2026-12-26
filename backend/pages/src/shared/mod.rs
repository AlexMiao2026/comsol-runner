//! What more than one page uses.

pub mod job;
pub use comsolq_shared::queue::RunCounts;
mod storage;
pub use storage::{Storage, StoragePart};
mod sidebar;
pub use sidebar::{SideComputer, Sidebar};
mod memory;
mod resources;
pub use memory::{RamReading, ram};
pub use resources::{ResourceUsage, resources};

use crate::PageName;
use comsolq_shared::settings::{self, Machine};
pub(crate) use comsolq_shared::settings::{HelperState, Ram, Sample};
#[cfg(test)]
pub(crate) use comsolq_shared::settings::{Pressure, Utilization};
use comsolq_shared::{Request, State, work};
use serde::Serialize;

/// The owner's window can work across projects and has no current project or agent session.
pub fn owner_work(action: work::Action, dry_run: bool) -> Request {
    let context = work::Context { dry_run, ..work::Context::owner() };
    work::Request { context, action }.into()
}

/// What an intent leads to, apart from what the page remembers.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Draw,
    /// The engine has to do it.
    Ask(Request),
    /// Another page shows this job or computer.
    Show(PageName, String),
}

/// A name and its value.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Fact {
    pub name: String,
    pub value: String,
}

/// Something to choose, and whether it is chosen.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Choice {
    pub name: String,
    pub picked: bool,
}

/// A sentence, and how serious it is.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Remark {
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Tone {
    Good,
    Plain,
    Warn,
    Bad,
}

/// The control for a registered helper in Settings.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct HelperControl {
    pub label: String,
    pub hint: String,
    pub connect: bool,
    pub enabled: bool,
}

impl HelperControl {
    fn managed_here(state: &State, machine: &Machine) -> bool {
        !state.via_helper && machine.address.is_some()
    }

    pub(crate) fn can_open_settings(state: &State, machine: &Machine) -> bool {
        !machine.online && Self::managed_here(state, machine)
    }

    pub(crate) fn of(state: &State, machine: &Machine) -> Option<Self> {
        use HelperState::*;
        if !Self::managed_here(state, machine) {
            return None;
        }
        let (label, hint, connect, enabled) = match machine.helper {
            Some(Draining) => ("Cancel stop", "Keep the helper running.", true, true),
            Some(Connecting) => ("Connecting…", "Waiting for the helper to connect.", true, false),
            Some(Closing) => ("Stopping…", "Waiting for the helper to stop.", false, false),
            None if machine.online => (
                "Stop helper",
                "Stop taking new jobs and close the helper after jobs and transfers finish.",
                false,
                true,
            ),
            Some(Stopped | Failed) | None => ("Reconnect", "Start the helper if needed and reconnect.", true, true),
        };
        Some(Self { label: label.into(), hint: hint.into(), connect, enabled })
    }

    pub(crate) fn request(machine: String, connect: bool) -> Next {
        Next::Ask(settings::Request::Helper { machine, connect }.into())
    }
}

pub(crate) fn closed_tone(machine: &Machine) -> Tone {
    match machine.helper {
        Some(HelperState::Failed) | None => Tone::Warn,
        Some(_) => Tone::Plain,
    }
}

/// Which picture stands for a computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum System {
    Windows,
    Mac,
    Linux,
}

impl System {
    pub fn of(system: &str) -> Self {
        let system = system.to_lowercase();
        if system.contains("windows") {
            Self::Windows
        } else if system.contains("mac") {
            Self::Mac
        } else {
            Self::Linux
        }
    }
}

/// Every word of the search stands somewhere in the text.
pub fn matches(search: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    search.to_lowercase().split_whitespace().all(|word| text.contains(word))
}
