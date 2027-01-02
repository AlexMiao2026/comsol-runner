use crate::experiment::Experiment;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Inside {
        folder: String,
    },
    /// The command needs the path and contents together.
    Details {
        folder: String,
    },
    /// Read several folders together for search and bulk selection.
    Index {
        folders: Vec<Search>,
    },
}

/// Only words that were not found in the folder metadata still need to match a path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Search {
    pub id: String,
    pub words: Vec<String>,
    /// Words matched by individual batch members, never by their shared originals.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    members: BTreeMap<String, Vec<String>>,
}

impl Search {
    pub fn new(folder: &Folder, words: &[String]) -> Self {
        let text = format!("{} {} {} {}", folder.id, folder.name, folder.project, folder.agent).to_lowercase();
        let mut search = Self { id: folder.id.clone(), words: Vec::new(), members: BTreeMap::new() };
        for word in words.iter().filter(|word| !text.contains(word.as_str())) {
            let matched = folder.experiments.iter().filter(|(_, e)| e.matches(word)).collect::<Vec<_>>();
            if !matched.is_empty() && matched.len() == folder.runs as usize {
                continue;
            }
            search.words.push(word.clone());
            for (job, _) in matched {
                search.members.entry(job.clone()).or_default().push(word.clone());
            }
        }
        search
    }

    pub fn accepts(&self, file: &Inside) -> bool {
        if self.words.is_empty() {
            return true;
        }
        let path = format!("{}/{}/{}", self.id, file.category.id(), file.name).to_lowercase();
        let matched = file.name.split_once('/').and_then(|(run, _)| self.members.get(run));
        self.words.iter().all(|word| path.contains(word) || matched.is_some_and(|words| words.contains(word)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The script or model and its input files, as they were handed in.
    Original,
    /// Tables, pictures and animations.
    Results,
    Model,
    /// Of COMSOL and of the runner.
    Logs,
    /// Everything else, such as recovery files.
    Other,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Original, Self::Results, Self::Model, Self::Logs, Self::Other];

    /// Its name on the command line, in the database and as a folder.
    pub fn id(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Results => "results",
            Self::Model => "model",
            Self::Logs => "logs",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    /// The number of the job or batch.
    pub id: String,
    /// Keyed by the immutable job number, including the member suffix for batches.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub experiments: BTreeMap<String, Experiment>,
    pub name: String,
    pub project: String,
    pub agent: String,
    pub path: String,
    pub runs: u32,
    pub files: u32,
    /// Unfinished runs protect the entire folder from cleaning.
    pub open: bool,
    #[serde(rename = "endedAt")]
    pub ended_at: f64,
    pub sizes: Sizes,
    pub unfetched: bool,
    /// A partial fetch changes the listing even while other results remain uncollected.
    #[serde(rename = "unfetchedCount")]
    pub unfetched_count: u32,
}

impl Folder {
    pub fn experiment_for(&self, file: &Inside) -> Option<&Experiment> {
        if let Some(experiment) = self.experiments.get(&self.id) {
            return Some(experiment);
        }
        self.experiments.get(file.name.split_once('/')?.0)
    }
}

/// MB of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sizes {
    pub original: f64,
    pub results: f64,
    pub model: f64,
    pub logs: f64,
    pub other: f64,
}

impl Sizes {
    pub fn of(&self, kind: Kind) -> f64 {
        match kind {
            Kind::Original => self.original,
            Kind::Results => self.results,
            Kind::Model => self.model,
            Kind::Logs => self.logs,
            Kind::Other => self.other,
        }
    }

    pub fn of_mut(&mut self, kind: Kind) -> &mut f64 {
        match kind {
            Kind::Original => &mut self.original,
            Kind::Results => &mut self.results,
            Kind::Model => &mut self.model,
            Kind::Logs => &mut self.logs,
            Kind::Other => &mut self.other,
        }
    }

    pub fn all(&self) -> f64 {
        Kind::ALL.iter().map(|kind| self.of(*kind)).sum()
    }
}

/// A single recorded path, relative to its category and including its run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inside {
    pub category: Kind,
    pub name: String,
    pub mb: f64,
    pub unfetched: bool,
    /// Local file system times on the queue host, in seconds since the epoch.
    #[serde(default, rename = "createdAt")]
    pub created_at: Option<f64>,
    #[serde(default, rename = "modifiedAt")]
    pub modified_at: Option<f64>,
}

/// Exact cleaning uses the same labels as the preview, including a batch run when present.
pub fn file_folder(label: &str) -> Result<&str, String> {
    let mut parts = label.splitn(3, '/');
    if let (Some(folder), Some(kind), Some(name)) = (parts.next(), parts.next(), parts.next())
        && crate::work::valid_job_id(folder)
        && !folder.contains('.')
        && Kind::ALL.iter().any(|k| k.id() == kind)
        && valid_path(name)
    {
        return Ok(folder);
    }
    Err(format!("Expected an exact path like J1/results/tip.csv, got {label}."))
}

pub fn valid_path(name: &str) -> bool {
    name.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.ends_with(['.', ' '])
            && !part.contains([':', '\\'])
            && !part.chars().any(char::is_control)
    })
}
