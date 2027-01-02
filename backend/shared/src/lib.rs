//! ```text
//!  comsolq, window ---- Call ----> engine      one line of JSON each, over a local socket
//!                  <--- Answer ---
//! ```
//!
//! The five pages share [`queue`], [`files`] and [`settings`] requests.

pub mod connection;
pub mod experiment;
pub mod files;
pub mod python;
pub mod queue;
pub mod settings;
pub mod starting;
pub mod updates;
pub mod words;
pub mod work;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// [`OWNER`], or an agent by the name of its program.
    pub who: String,
    /// What was typed, if it came from the command line. The history shows it.
    pub command: Option<String>,
    pub request: Request,
}

pub const OWNER: &str = "owner";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    State,
    /// The state now and after every change, until the connection is closed.
    Watch,
    /// Wake a command that reads its own scoped report.
    Notify,
    Queue(queue::Request),
    Files(files::Request),
    Settings(settings::Request),
    Work(Box<work::Request>),
    /// Takes a change back. Its number stood in the answer to it.
    Undo {
        number: i64,
        context: work::Context,
    },
    Quit,
}

impl From<queue::Request> for Request {
    fn from(request: queue::Request) -> Self {
        Self::Queue(request)
    }
}

impl From<work::Request> for Request {
    fn from(request: work::Request) -> Self {
        Self::Work(Box::new(request))
    }
}

impl From<files::Request> for Request {
    fn from(request: files::Request) -> Self {
        Self::Files(request)
    }
}

impl From<settings::Request> for Request {
    fn from(request: settings::Request) -> Self {
        Self::Settings(request)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    /// It was done. The message is a full sentence, shown as it is.
    Done {
        message: String,
        undo: Option<i64>,
    },
    /// Nothing was changed, and this is why.
    Refused {
        message: String,
    },
    State(Box<State>),
    Pulse(Box<updates::Pulse>),
    Notice,
    Folder {
        path: String,
        files: Vec<files::Inside>,
    },
    Index(std::collections::HashMap<String, Vec<files::Inside>>),
    Report(Box<work::Report>),
    Inside {
        folder: String,
        files: Vec<files::Inside>,
    },
}

impl Answer {
    pub fn done(message: impl Into<String>, undo: Option<i64>) -> Self {
        Self::Done { message: message.into(), undo }
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused { message: message.into() }
    }
}

/// Times are Unix seconds unless specified. Memory and disk use GB, files use MB.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub now: f64,
    /// A zero means this engine would silently ignore experiment fields on submit.
    #[serde(default, skip_serializing_if = "unsupported")]
    pub experiment_version: u32,
    /// Zero means this engine cannot honor Python jobs or submission request IDs.
    #[serde(default, skip_serializing_if = "unsupported")]
    pub python_version: u32,
    #[serde(default, skip_serializing_if = "unsupported")]
    pub retry_version: u32,
    /// Interpreter reports by machine ID. Executable paths stay on the machine.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub python_environments: std::collections::BTreeMap<String, Vec<python::PythonEnvironment>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_codes: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub machine_codes: std::collections::BTreeMap<String, String>,
    /// Helper lifecycle changes are available only on the computer that owns the queue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_helper: bool,
    /// The whole queue is paused: nothing new starts.
    pub paused: bool,
    /// In the order the engine met them.
    pub projects: Vec<String>,
    pub batches: Vec<queue::Batch>,
    /// All runs that wait or go on, and the last ones that ended.
    pub jobs: Vec<queue::Job>,
    /// One group of waiting jobs that fits across the computers, in queue order.
    #[serde(default)]
    pub next_up: Vec<queue::Candidate>,
    /// First page of run history. Its timestamps are in milliseconds.
    #[serde(default)]
    pub timeline: queue::Timeline,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_counts: Option<queue::RunCounts>,
    /// All saved runs by project, including imports outside the first page.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub project_counts: std::collections::BTreeMap<String, queue::RunCounts>,
    pub folders: Vec<files::Folder>,
    pub machines: Vec<settings::Machine>,
    /// Peaks in time order by machine ID. Missing periods contain no samples.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub memory_history: std::collections::BTreeMap<String, Vec<settings::Sample>>,
}

fn unsupported(version: &u32) -> bool {
    *version == 0
}

impl State {
    pub fn machine(&self, id: &str) -> Option<&settings::Machine> {
        self.machines.iter().find(|m| m.id == id)
    }
}
