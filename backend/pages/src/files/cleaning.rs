//! A preview belongs to one selection. The server lists the files, including any it will keep.

use super::{Order, tree, words_for};
use crate::shared::{Next, owner_work};
use comsolq_shared::files::{Folder, Inside, Kind};
use comsolq_shared::work::Action;
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Cleaning {
    pub can_tick_all: bool,
    pub all_ticked: bool,
    pub partly_ticked: bool,
    pub text: String,
    pub size: String,
    pub paths: String,
    pub active: String,
    pub kinds: Vec<CleanChoice>,
    /// Empty when there are no uncollected results to include.
    pub warning: String,
    pub unfetched: bool,
    pub can_preview: bool,
    pub busy: String,
    pub error: String,
    pub preview: Option<CleanPreview>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct CleanChoice {
    pub order: Order,
    pub name: String,
    pub size: String,
    pub picked: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct CleanPreview {
    pub summary: String,
    pub action: String,
    pub notes: Vec<String>,
    pub files: Vec<String>,
    /// Return this value with Delete. Empty selections have no confirmation.
    pub confirmation: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Selection {
    folders: BTreeMap<String, Folder>,
    checked: BTreeMap<String, Inside>,
    // Copy the folder itself only when its checkbox was explicitly selected.
    directories: BTreeSet<String>,
    kinds: HashSet<Kind>,
    unfetched: bool,
    pending: Option<Request>,
    // The UI confirmation is single-use even if two previews have the same server token.
    preview: Option<(CleanPreview, String)>,
    number: u64,
    error: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    dry_run: bool,
    preview: String,
    bytes: u64,
    notes: Vec<String>,
    files: Vec<String>,
}

impl Selection {
    pub fn checked(&self, key: &str) -> bool {
        self.checked.get(key).is_some_and(|f| self.includes(f.category))
    }

    fn includes(&self, kind: Kind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    fn entries(&self) -> impl Iterator<Item = (&String, &Inside)> {
        self.checked.iter().filter(|(_, f)| self.includes(f.category))
    }

    pub fn count(&self, id: &str) -> usize {
        if self.checked.is_empty() {
            return 0;
        }
        let prefix = format!("{id}/");
        self.checked
            .range(prefix.clone()..)
            .take_while(|(key, _)| key.starts_with(&prefix))
            .filter(|(_, f)| self.includes(f.category))
            .count()
    }

    pub fn marked(&self, folder: &Folder, kind: Kind) -> f64 {
        if self.checked.is_empty() || !self.includes(kind) || folder.open {
            return 0.0;
        }
        let prefix = format!("{}/{}/", folder.id, kind.id());
        self.checked
            .range(prefix.clone()..)
            .take_while(|(key, _)| key.starts_with(&prefix))
            .filter(|(_, f)| !f.unfetched || self.unfetched)
            .map(|(_, f)| f.mb)
            .sum()
    }

    pub fn clear(&mut self) {
        self.checked.clear();
        self.folders.clear();
        self.directories.clear();
        self.kinds.clear();
        self.changed();
    }

    pub fn tick(&mut self, folder: &Folder, key: &str, picked: bool, files: &[&Inside], whole: bool) {
        if !self.kinds.is_empty() {
            self.checked.retain(|_, f| self.kinds.contains(&f.category));
            self.directories.clear();
            self.kinds.clear();
        }
        self.directories.retain(|p| !tree::under(key, p) && !tree::under(p, key));
        if whole && picked && !files.iter().any(|f| tree::key(folder, f) == key) {
            self.directories.insert(key.into());
        }
        for f in files {
            let label = tree::key(folder, f);
            if picked {
                self.checked.insert(label, (*f).clone());
            } else {
                self.checked.remove(&label);
            }
        }
        self.folders.insert(folder.id.clone(), folder.clone());
        self.folders
            .retain(|id, _| self.checked.range(format!("{id}/")..).next().is_some_and(|(p, _)| tree::under(p, id)));
        self.changed();
    }

    pub fn refresh(&mut self, state: &State) {
        if self.folders.is_empty() {
            return;
        }
        let unchanged = state.folders.iter().filter(|folder| self.folders.get(&folder.id) == Some(folder)).count();
        if unchanged != self.folders.len() {
            // The watcher can report deletion before the reply that clears the ticks.
            let deletion = self.pending.take().filter(|r| matches!(r, Request::Work(work) if !work.context.dry_run));
            self.clear();
            self.pending = deletion;
        }
    }

    fn changed(&mut self) {
        self.unfetched = false;
        self.invalidate();
    }

    pub fn invalidate(&mut self) {
        self.preview = None;
        self.pending = None;
        self.error.clear();
    }

    pub fn choose(&mut self, order: Order, picked: bool) -> Result<(), String> {
        let kind = Kind::ALL.into_iter().find(|&kind| Order::by(kind) == order).ok_or("Choose one kind of file.")?;
        if picked {
            if !self.checked.values().any(|f| f.category == kind) {
                return Err("No selected files of this kind.".into());
            }
            self.kinds.insert(kind);
        } else {
            self.kinds.remove(&kind);
        }
        self.changed();
        Ok(())
    }

    fn uncollected(&self) -> usize {
        self.entries().filter(|(_, f)| f.unfetched).count()
    }

    fn paths(&self) -> String {
        let mut paths = BTreeSet::new();
        for (key, _) in self.entries() {
            let (id, _) = key.split_once('/').unwrap();
            let mut path = key.as_str();
            if self.kinds.is_empty() {
                for (i, _) in key.match_indices('/') {
                    if self.directories.contains(&key[..i]) {
                        path = &key[..i];
                        break;
                    }
                }
            }
            paths.insert(tree::absolute(&self.folders[id], path));
        }
        paths.into_iter().collect::<Vec<_>>().join("\n")
    }

    fn active(&self) -> bool {
        self.folders.values().any(|f| f.open && self.count(&f.id) > 0)
    }

    pub fn include_unfetched(&mut self, include: bool) -> Result<(), String> {
        if include && self.uncollected() == 0 {
            return Err("No uncollected results are selected.".into());
        }
        self.unfetched = include;
        self.invalidate();
        Ok(())
    }

    fn request(&self, preview: Option<String>) -> Request {
        let dry_run = preview.is_none();
        let action = Action::Clean {
            jobs: vec![],
            kinds: vec![],
            files: Some(self.entries().map(|(key, _)| key.clone()).collect()),
            older_seconds: None,
            unfetched: self.unfetched,
            preview,
        };
        owner_work(action, dry_run)
    }

    pub fn preview(&mut self) -> Result<Next, String> {
        if self.pending.is_some() || self.entries().next().is_none() || self.active() {
            return Err("Select files from finished jobs first.".into());
        }
        self.invalidate();
        let request = self.request(None);
        self.pending = Some(request.clone());
        Ok(Next::Ask(request))
    }

    pub fn delete(&mut self, confirmation: &str) -> Result<Next, String> {
        let Some((_, token)) = self.preview.as_ref().filter(|(p, _)| p.confirmation.as_deref() == Some(confirmation))
        else {
            return Err("Check the preview again before deleting files.".into());
        };
        let request = self.request(Some(token.clone()));
        self.preview = None;
        self.pending = Some(request.clone());
        Ok(Next::Ask(request))
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Work(work) = request else { return false };
        if !matches!(work.action, Action::Clean { .. }) {
            return false;
        }
        let dry = work.context.dry_run;
        if self.pending.as_ref() != Some(request) {
            return dry;
        }
        self.pending = None;
        if !dry {
            if matches!(answer, Answer::Report(report) if report.code == 0 && report.undo.is_some()) {
                self.clear();
            }
            return false;
        }
        match answer {
            Answer::Report(report) if report.code != 0 => self.error.clone_from(&report.message),
            Answer::Report(report) => {
                let parsed = Manifest::deserialize(&report.data);
                if let Ok(manifest) = parsed
                    && manifest.dry_run
                    && !manifest.preview.trim().is_empty()
                    && manifest
                        .files
                        .iter()
                        .all(|key| self.checked(key) && (self.unfetched || !self.checked[key].unfetched))
                    && manifest.files.iter().collect::<HashSet<_>>().len() == manifest.files.len()
                {
                    self.number += 1;
                    let count = words::plural(manifest.files.len() as i64, "file");
                    let size = words::size(manifest.bytes as f64 / (1024.0 * 1024.0));
                    let jobs = manifest
                        .files
                        .iter()
                        .filter_map(|p| p.split_once('/').map(|(id, _)| id))
                        .collect::<HashSet<_>>();
                    let jobs = words::plural(jobs.len() as i64, "job");
                    let preview = CleanPreview {
                        action: if manifest.files.is_empty() {
                            "No files to remove".into()
                        } else {
                            format!("Remove {count}")
                        },
                        summary: format!("{size} · {jobs} · Run history stays."),
                        confirmation: (!manifest.files.is_empty()).then(|| self.number.to_string()),
                        files: manifest.files,
                        notes: manifest.notes,
                    };
                    self.preview = Some((preview, manifest.preview));
                } else {
                    self.error = "Could not read the list of files. Preview again.".into();
                }
            }
            Answer::Refused { message } => self.error.clone_from(message),
            _ => self.error = "The engine did not send a preview.".into(),
        }
        true
    }

    pub fn view(&self, ended: usize, selected: usize, shown: usize, mb: f64) -> Cleaning {
        let count = self.entries().count();
        let uncollected = self.uncollected();
        let kinds = if count == 0 {
            vec![]
        } else {
            Kind::ALL
                .map(|kind| {
                    let files = self.checked.values().filter(|f| f.category == kind);
                    let enabled = files.clone().next().is_some();
                    CleanChoice {
                        order: Order::by(kind),
                        name: words_for(kind).0.into(),
                        size: words::size(files.map(|f| f.mb).sum()),
                        picked: self.kinds.contains(&kind),
                        enabled,
                    }
                })
                .into()
        };
        let active = self.active();
        Cleaning {
            can_tick_all: ended > 0,
            all_ticked: selected > 0 && selected == ended,
            partly_ticked: selected > 0 && selected < ended,
            paths: self.paths(),
            active: if active { "Active job files can only be copied.".into() } else { String::new() },
            text: if count == 0 {
                "Job files".into()
            } else {
                format!("{} selected", words::plural(count as i64, "file"))
            },
            size: if count == 0 {
                format!("{} · {}", words::plural(shown as i64, "file"), words::size(mb))
            } else {
                words::size(self.entries().map(|(_, f)| f.mb).sum())
            },
            kinds,
            warning: if uncollected == 0 || active {
                String::new()
            } else {
                format!("{} not yet collected.", words::plural(uncollected as i64, "file"))
            },
            unfetched: self.unfetched,
            can_preview: self.pending.is_none() && count > 0 && !active,
            busy: match &self.pending {
                Some(Request::Work(work)) if work.context.dry_run => "Checking files…",
                Some(_) => "Deleting…",
                None => "",
            }
            .into(),
            error: self.error.clone(),
            preview: self.preview.as_ref().map(|(preview, _)| preview.clone()),
        }
    }
}
