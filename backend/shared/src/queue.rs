use serde::{Deserialize, Serialize};

mod hold;
pub use hold::{Hold, HoldReason};
pub mod progress;
pub mod watch;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Pause {
        paused: bool,
    },
    /// One consistent set of totals, optionally including the scheduler's forecast.
    Progress {
        scope: progress::Scope,
        eta: bool,
    },
    /// Initial job snapshot or a page of changes strictly after a saved cursor.
    Changes {
        project: Option<String>,
        after: Option<String>,
    },
    /// One page of ended runs, newest first.
    Timeline {
        offset: u64,
    },
    /// Busy intervals for zoom and idle compression, independent of the history list.
    TimelinePeriods,
    /// A bounded reply, continued until every run intersecting the view has arrived.
    TimelineRange {
        from_ms: i64,
        until_ms: i64,
        offset: u64,
    },
    /// Copy another queue's local runs into history only.
    ImportTimeline {
        source: String,
        timeline: Timeline,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timeline {
    pub runs: Vec<RunRecord>,
    /// All ended runs, including those outside this page.
    pub total: u64,
}

/// All terminal runs across the local queue and imported history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCounts {
    pub done: u64,
    pub failed: u64,
    pub stopped: u64,
}

impl RunCounts {
    pub fn total(self) -> u64 {
        self.done + self.failed + self.stopped
    }
}

/// An ended job. Both times are milliseconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunRecord {
    /// Older timelines contain only COMSOL runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub python: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<crate::experiment::Experiment>,
    /// Empty for this queue. The source and job ID together identify a run.
    pub source: String,
    pub id: String,
    pub name: String,
    pub project: String,
    pub machine: String,
    pub machine_name: String,
    /// Physical cores on the computer, distinct from the cores booked for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Older exports did not record the priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    pub cores: Option<u32>,
    pub start_ms: Option<i64>,
    pub end_ms: i64,
    pub state: JobState,
    pub replay: bool,
}

impl RunRecord {
    pub fn display_id(&self) -> &str {
        self.experiment.as_ref().map_or(&self.id, |experiment| &experiment.display_id)
    }
}

/// A possible placement for a waiting job. It reserves no resources.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub machine: String,
    pub cores: u32,
    /// GB of RAM.
    pub memory: u32,
    pub gpu: bool,
}

/// Several runs that were handed in with one command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub id: String,
    pub name: String,
}

/// A name and a value, such as `gap` and `0.4 mm`.
pub type Param = (String, String);

/// One run: a job of its own, or one run of a batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<crate::experiment::Experiment>,
    /// `J141`, or `J142.4` for run 4 of a batch.
    pub id: String,
    pub batch: Option<String>,
    pub name: String,
    pub project: String,
    pub agent: String,
    pub file: String,
    pub params: Vec<Param>,
    /// Batch differences include `file` when runs use different files.
    pub own: Vec<Param>,
    pub state: JobState,
    /// Includes ended attempts, so a return to waiting is visible to an open editor.
    #[serde(default)]
    pub attempts: i64,
    #[serde(default = "default_retries")]
    pub retries: u32,
    #[serde(default)]
    pub retries_used: u32,
    /// It waits and is held back. Others pass it.
    pub paused: bool,
    /// A Cutoff run that must finish before this job restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart_after: Option<String>,
    pub priority: Priority,
    /// Its place among the jobs of the same priority.
    pub order: i64,
    /// Whether its solved model is kept. `None`: it solves nothing.
    pub keep_model: Option<bool>,
    pub set: Fixed,

    /// Where it runs or ran. A waiting job has only the target in `set`.
    pub machine: Option<String>,
    pub cores: Option<u32>,
    pub memory: Option<u32>,
    pub gpu: bool,
    pub can_use_gpu: bool,
    pub start: Option<f64>,
    pub end: Option<f64>,

    pub percent: u8,
    pub step: Step,
    /// What it does while it does not solve, such as `Building the mesh`.
    pub stage: String,
    pub in_use: Option<InUse>,
    /// Why it waits, or why it stopped. A full sentence, as the next two.
    pub why: String,
    /// Failed placements in display order, main reason first. Empty on a successful placement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<Hold>,
    pub error: String,
    pub warning: String,
    /// Invalidate the selected log without broadcasting its text.
    #[serde(default)]
    pub log_offsets: [u64; 2],
    /// The last lines of its log.
    pub log: Vec<String>,
    pub ended_at: Option<f64>,
    /// When its agent heard of the end.
    pub told_at: Option<f64>,
}

pub fn default_retries() -> u32 {
    1
}

impl Job {
    pub fn is_python(&self) -> bool {
        crate::python::is_script(&self.file)
    }

    pub fn runtime(&self) -> &'static str {
        crate::python::runtime(&self.file)
    }

    pub fn display_id(&self) -> &str {
        self.experiment.as_ref().map_or(&self.id, |experiment| &experiment.display_id)
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state, JobState::Running | JobState::Stopping)
    }

    pub fn is_waiting(&self) -> bool {
        self.state == JobState::Waiting
    }

    pub fn is_ended(&self) -> bool {
        !self.is_active() && !self.is_waiting()
    }

    /// The submission ID also names the shared folder.
    pub fn submission(&self) -> &str {
        self.batch.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Waiting,
    Running,
    Stopping,
    Done,
    Failed,
    Stopped,
}

/// In the order of the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Cutoff,
    High,
    Medium,
    Low,
}

/// What the owner or an agent has fixed. The runner chooses what is `None`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fixed {
    pub machine: Option<String>,
    pub cores: Option<u32>,
    pub memory: Option<u32>,
    pub gpu: Option<Gpu>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Gpu {
    On,
    Off,
}

/// How far a run is, in steps of its own kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// `Frequency`, `Load step`, `Image`
    pub word: String,
    pub done: u32,
    /// `None`: the script did not say.
    pub total: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InUse {
    pub cores: f64,
    pub memory: f64,
    /// Private Windows Commit in GiB. Other platforms have no equivalent reading.
    pub commit: Option<f64>,
}
