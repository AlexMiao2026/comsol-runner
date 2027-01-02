//! Work requested by a command or a window. Only the engine expands a batch or chooses where to run it.

use crate::files::Kind;
use crate::python::{PythonJob, is_script};
use crate::queue::{Fixed, Gpu, Job, JobState, Param, Priority};
use crate::settings::Change;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A submission or one run in it, written as J141 or J142.4.
pub fn valid_job_id(word: &str) -> bool {
    let positive = |s: &str| s.parse::<i64>().is_ok_and(|n| n > 0 && n.to_string() == s);
    let Some(id) = word.strip_prefix('J') else { return false };
    let (submission, run) = id.split_once('.').map_or((id, None), |(id, run)| (id, Some(run)));
    positive(submission) && run.is_none_or(positive)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub context: Context,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    /// The canonical project path for commands. The owner's window has no current project.
    pub project: String,
    pub session: Option<String>,
    pub any: bool,
    pub dry_run: bool,
}

impl Context {
    pub fn owner() -> Self {
        Self { project: String::new(), session: None, any: true, dry_run: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    LinkExperiment {
        job: String,
        experiment: String,
    },
    RegisterProject {
        code: String,
        name: String,
    },
    MachineCode {
        id: String,
        code: String,
    },
    Submit(Submit),
    Measure(Measure),
    Show {
        jobs: Vec<String>,
        /// None leaves the log out.
        lines: Option<u32>,
        /// Return a short line per stage or 10 percent. Code 4 while something is still going.
        follow: bool,
    },
    Set {
        jobs: Vec<String>,
        change: Changes,
    },
    /// A separate action makes an older engine refuse the edit instead of ignoring the guard.
    GuardedSet {
        expected: Vec<EditState>,
        change: Changes,
    },
    Move {
        jobs: Vec<String>,
        place: Place,
        /// None adjusts priority only as far as the move needs.
        priority: Option<Priority>,
        /// Window moves apply only to the waiting list the owner saw.
        expected: Option<WaitingOrder>,
        machine: Option<Choice<String>>,
    },
    Pause {
        jobs: Vec<String>,
        paused: bool,
    },
    Stop {
        jobs: Vec<String>,
        mine: bool,
        waiting_only: bool,
        keep: bool,
        note: Option<String>,
    },
    Again {
        jobs: Vec<String>,
        change: Changes,
    },
    /// One check. With no news, return code 4 and data.pending = true, with the current status as message.
    /// A first result also has code 4 but is news. The caller watches the state between checks.
    Wait {
        jobs: Vec<String>,
        wake: bool,
    },
    Retries {
        default: Option<u32>,
    },
    Inbox {
        all: bool,
    },
    /// Unread messages at the beginning of another command's answer.
    Prefix,
    /// Confirm a delivery only after the command has printed its answer.
    Receipt {
        token: u64,
        /// JSON includes the full list even when the text was shortened.
        json: bool,
    },
    Fetch {
        jobs: Vec<String>,
        kinds: Vec<Kind>,
        to: String,
        replace: bool,
    },
    Clean {
        /// Exact paths require empty jobs and kinds so an older engine cannot widen the selection.
        files: Option<Vec<String>>,
        jobs: Vec<String>,
        kinds: Vec<Kind>,
        older_seconds: Option<u64>,
        unfetched: bool,
        preview: Option<String>,
    },
    /// Return submission IDs for the exact project root in data.ids. Names alone need not be unique.
    Mine,
    /// The full list of ended jobs, including those no longer shown in the live state.
    History {
        /// A window reads complete submissions before this (last end, submission id) pair.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<(i64, i64)>,
        last_seconds: Option<u64>,
        project: Option<String>,
        state: Option<String>,
        search: Option<String>,
    },
    Machine(Machine),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Submit {
    /// A retry of the same submission can use the same key to recover the original answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub python: Option<Box<PythonJob>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<Box<crate::experiment::ExperimentSpec>>,
    /// Absolute paths in command order.
    pub files: Vec<String>,
    pub params: Vec<Param>,
    pub each: Vec<(String, Vec<String>)>,
    /// Absolute path of the CSV file, read by the engine.
    pub runs: Option<String>,
    pub name: Option<String>,
    /// Names the project within Context.project, which still determines ownership.
    pub project: Option<String>,
    pub study: Option<String>,
    pub tell: Tell,
    pub again: bool,
    pub change: Changes,
}

impl Submit {
    /// Command parsing and input capture must agree on the runtime before staging any files.
    pub fn python_options(&self) -> Result<Option<PythonJob>, String> {
        if !self.files.iter().any(is_script) {
            if self.python.is_some() {
                return Err("Use Python options only with a .py script.".into());
            }
            return Ok(None);
        }
        if !self.files.iter().all(is_script) {
            return Err("Submit Python scripts and COMSOL work separately.".into());
        }
        if self.study.is_some() || self.change.keep_model.is_some() {
            return Err("Python jobs have no COMSOL study or model to keep.".into());
        }
        let job = self.python.as_deref().cloned().unwrap_or_default();
        job.validate()?;
        Ok(Some(job))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tell {
    End,
    First,
    Each,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Measure {
    File { file: String, params: Vec<Param>, study: Option<String> },
    Unknowns { unknowns: u64, kind: ModelKind },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    Sweep,
    Eigen,
    Load,
}

pub const CUTOFF_WARNING: &str = "Cutoff may interrupt lower-priority jobs.";

/// Order and grouping of the waiting rows. The engine and the window compare the same snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaitingOrder(Vec<WaitingRun>);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct WaitingRun {
    id: String,
    priority: Priority,
    order: i64,
    machine: Option<String>,
    held: Option<String>,
    paused: bool,
}

impl WaitingOrder {
    pub fn of(state: &crate::State) -> Self {
        Self(
            state
                .jobs
                .iter()
                .filter(|job| job.is_waiting())
                .map(|job| WaitingRun {
                    id: job.id.clone(),
                    priority: job.priority,
                    order: job.order,
                    machine: job.set.machine.clone(),
                    held: job.restart_after.clone(),
                    paused: job.paused,
                })
                .collect(),
        )
    }
}

/// The exact run and editable values seen when the editor opened. Clock and usage changes do not matter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditState {
    pub id: String,
    pub state: JobState,
    pub attempts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
    #[serde(deserialize_with = "edit_settings")]
    pub set: Fixed,
    pub priority: Priority,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub keep_model: Option<bool>,
    pub can_use_gpu: bool,
}

// Missing settings must not be interpreted as explicit automatic choices in a guard.
fn edit_settings<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Fixed, D::Error> {
    let fields = Value::deserialize(input)?;
    let fixed = Fixed::deserialize(&fields).map_err(serde::de::Error::custom)?;
    if fields != serde_json::json!(fixed) {
        return Err(serde::de::Error::custom("Expected the complete set of job settings."));
    }
    Ok(fixed)
}

impl EditState {
    pub fn of(job: &Job) -> Self {
        Self {
            id: job.id.clone(),
            state: job.state,
            attempts: job.attempts,
            retries: Some(job.retries),
            set: job.set.clone(),
            priority: job.priority,
            keep_model: job.keep_model,
            can_use_gpu: job.can_use_gpu,
        }
    }
}

/// An absent field leaves the current value alone. Auto explicitly clears a fixed choice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Changes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
    pub priority: Option<Priority>,
    pub cores: Option<Choice<u32>>,
    pub memory: Option<Choice<u32>>,
    pub machine: Option<Choice<String>>,
    pub gpu: Option<Choice<Gpu>>,
    pub keep_model: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice<T> {
    Auto,
    Fixed(T),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    First,
    Last,
    Before(String),
    After(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Machine {
    Add {
        name: String,
        address: String,
        limits: Change,
    },
    Edit {
        machine: String,
        name: Option<String>,
        address: Option<String>,
        comsol: Option<String>,
        folder: Option<String>,
        limits: Change,
    },
    Check {
        machine: String,
    },
    Remove {
        machine: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub message: String,
    pub data: Value,
    pub code: u8,
    pub undo: Option<i64>,
}
