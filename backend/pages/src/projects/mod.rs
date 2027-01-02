//! Project selection lives here. Only the window can route a selection to another page.

use crate::shared::{
    RunCounts, Storage,
    job::{Look, Row, last_seen, matches_run},
    matches,
};
use comsolq_shared::State;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum ProjectsIntent {
    Find { text: String },
    Pick { name: String },
    Sort,
    Filter { filter: ProjectFilter },
    Runs { mode: ProjectMode },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum ProjectFilter {
    #[default]
    All,
    Running,
    Queued,
    Failed,
    Idle,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum ProjectMode {
    #[default]
    All,
    Active,
    Queued,
    Finished,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectsView {
    pub query: String,
    pub filter: ProjectFilter,
    pub sort: String,
    pub choices: Vec<ProjectChoice>,
    pub selected: Option<ProjectDetail>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectChoice {
    pub name: String,
    pub hue: u8,
    pub summary: String,
    pub issue: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectDetail {
    pub name: String,
    pub hue: u8,
    pub about: String,
    pub counts: Vec<ProjectCount>,
    pub mode: ProjectMode,
    pub runs: Vec<ProjectRun>,
    pub more: String,
    pub storage: Storage,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectCount {
    pub label: String,
    pub value: String,
    pub look: Look,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectRun {
    pub id: String,
    pub group: String,
    pub badge: String,
    pub name: String,
    pub hue: u8,
    pub machine: String,
    pub cpu: String,
    pub priority: String,
    pub priority_hue: u8,
    pub status: String,
    pub look: Look,
    pub elapsed: String,
    pub about: String,
}

#[derive(Default)]
pub struct Memory {
    query: String,
    pick: Option<String>,
    filter: ProjectFilter,
    descending: bool,
    mode: ProjectMode,
}

#[derive(Default)]
struct Counts {
    running: u32,
    queued: u32,
    offline: u32,
    ended: RunCounts,
}

impl Counts {
    fn idle(&self) -> bool {
        self.running + self.queued + self.offline == 0
    }
    fn accepts(&self, filter: ProjectFilter) -> bool {
        match filter {
            ProjectFilter::All => true,
            ProjectFilter::Running => self.running > 0,
            ProjectFilter::Queued => self.queued > 0,
            ProjectFilter::Failed => self.ended.failed > 0,
            ProjectFilter::Idle => self.idle(),
        }
    }
    fn summary(&self) -> String {
        if self.idle() {
            return "Idle".into();
        }
        [(self.running, "running"), (self.queued, "queued"), (self.offline, "last seen")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, word)| format!("{n} {word}"))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

impl Memory {
    pub fn act(&mut self, intent: ProjectsIntent) {
        match intent {
            ProjectsIntent::Find { text } => self.query = text,
            ProjectsIntent::Pick { name } => self.select(Some(name)),
            ProjectsIntent::Sort => self.descending = !self.descending,
            ProjectsIntent::Filter { filter } => self.filter = filter,
            ProjectsIntent::Runs { mode } => self.mode = mode,
        }
    }
    fn select(&mut self, pick: Option<String>) {
        if self.pick != pick {
            self.mode = ProjectMode::All;
            self.pick = pick;
        }
    }
    pub fn view(&mut self, state: &State, rows: Vec<Row>, more: String) -> ProjectsView {
        let mut index: BTreeMap<&str, Counts> = BTreeMap::new();
        for name in &state.projects {
            index.entry(name).or_default();
        }
        for (name, counts) in &state.project_counts {
            index.entry(name).or_default().ended = *counts;
        }
        for f in &state.folders {
            index.entry(&f.project).or_default();
        }
        for job in &state.jobs {
            let item = index.entry(&job.project).or_default();
            if job.is_waiting() {
                item.queued += 1;
            }
            if job.is_active() {
                if last_seen(state, job).is_some() {
                    item.offline += 1;
                } else {
                    item.running += 1;
                }
            }
        }
        // Example data and earlier snapshots can omit aggregate history.
        for row in &rows {
            let item = index.entry(&row.project).or_default();
            if !state.project_counts.contains_key(&row.project) {
                for part in &row.progress.parts {
                    match part.look {
                        Look::Done => item.ended.done += u64::from(part.runs),
                        Look::Failed => item.ended.failed += u64::from(part.runs),
                        Look::Stopped => item.ended.stopped += u64::from(part.runs),
                        _ => {}
                    }
                }
            }
        }
        let codes: BTreeMap<_, _> = state.project_codes.iter().map(|(code, name)| (name.as_str(), code)).collect();
        let matching_projects: HashSet<_> = rows
            .iter()
            .filter(|r| !self.query.is_empty() && matches_run(&self.query, &r.project, r.experiment_id()))
            .map(|r| r.project.as_str())
            .collect();
        let mut choices: Vec<_> = index
            .iter()
            .enumerate()
            .filter(|(_, (name, c))| {
                c.accepts(self.filter)
                    && (matches(&self.query, name)
                        || matching_projects.contains(**name)
                        || codes.get(**name).is_some_and(|code| code.eq_ignore_ascii_case(self.query.trim())))
            })
            .map(|(i, (&name, c))| ProjectChoice {
                name: name.into(),
                hue: (i % 5) as u8,
                summary: codes.get(name).map_or_else(|| c.summary(), |code| format!("{code} · {}", c.summary())),
                issue: if c.ended.failed == 0 { String::new() } else { format!("{} failed", c.ended.failed) },
            })
            .collect();
        if self.descending {
            choices.reverse();
        }
        let chosen = choices.iter().find(|p| Some(&p.name) == self.pick.as_ref()).or_else(|| choices.first());
        self.select(chosen.map(|p| p.name.clone()));
        let selected = chosen.map(|p| {
            let c = &index[p.name.as_str()];
            let counts = [
                ("Running", u64::from(c.running), Look::Running),
                ("Queued", u64::from(c.queued), Look::Waiting),
                ("Done", c.ended.done, Look::Done),
                ("Failed", c.ended.failed, Look::Failed),
                ("Stopped", c.ended.stopped, Look::Stopped),
            ]
            .into_iter()
            .map(|(label, value, look)| ProjectCount { label: label.into(), value: value.to_string(), look })
            .collect();
            let storage = Storage::of(state.folders.iter().filter(|f| f.project == p.name));
            let about = storage.about.clone();
            let mut previous = String::new();
            let runs = rows
                .iter()
                .filter(|r| r.project == p.name)
                .filter(|r| self.query.is_empty() || matches_run(&self.query, &r.project, r.experiment_id()))
                .filter(|r| match self.mode {
                    ProjectMode::All => true,
                    ProjectMode::Active => r.progress.parts.iter().any(|part| part.look == Look::Running),
                    ProjectMode::Queued => {
                        r.progress.parts.iter().any(|part| matches!(part.look, Look::Waiting | Look::Paused))
                    }
                    ProjectMode::Finished => matches!(r.look, Look::Done | Look::Stopped | Look::Failed),
                })
                .map(|r| ProjectRun {
                    id: r.id.clone(),
                    group: r.heading(&mut previous),
                    badge: r.display_id.clone(),
                    name: r.name.clone(),
                    hue: r.hue,
                    machine: r.machine.clone(),
                    cpu: r.cores.clone(),
                    priority: r.priority.clone(),
                    priority_hue: r.priority_hue,
                    status: if r.last_seen {
                        "Last seen".into()
                    } else {
                        format!("{} {}", r.status, r.progress.percent).trim().to_string()
                    },
                    look: r.look,
                    elapsed: r.elapsed.clone(),
                    about: r.about.clone(),
                })
                .collect();
            ProjectDetail { name: p.name.clone(), hue: p.hue, about, counts, mode: self.mode, runs, more, storage }
        });
        ProjectsView {
            query: self.query.clone(),
            filter: self.filter,
            sort: if self.descending { "Z–A ↓" } else { "A–Z ↑" }.into(),
            choices,
            selected,
        }
    }
}
