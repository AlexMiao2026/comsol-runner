//! What more than one page uses.

use crate::PageName;
use comsolq_shared::{Request, work};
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
    /// Another page shows this job.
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
