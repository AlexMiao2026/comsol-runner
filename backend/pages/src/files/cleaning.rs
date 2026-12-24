//! A preview belongs to one selection. The server lists the files, including any it will keep.

use super::{Order, words_for};
use crate::shared::{Next, owner_work};
use comsolq_shared::files::{Folder, Kind};
use comsolq_shared::work::Action;
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Cleaning {
    pub can_tick_all: bool,
    pub all_ticked: bool,
    pub partly_ticked: bool,
    pub text: String,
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
    pub notes: Vec<String>,
    pub files: Vec<String>,
    /// Return this value with Delete. Empty selections have no confirmation.
    pub confirmation: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Selection {
    folders: BTreeMap<String, Folder>,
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
    pub fn has(&self, folder: &Folder) -> bool {
        self.folders.contains_key(&folder.id)
    }

    pub fn marked(&self, folder: &Folder, kind: Kind) -> bool {
        self.has(folder)
            && self.kinds.contains(&kind)
            && folder.sizes.of(kind) > 0.0
            && !(kind == Kind::Results && folder.unfetched && !self.unfetched)
    }

    pub fn replace(&mut self, folders: Vec<&Folder>) {
        self.folders = folders.into_iter().map(|f| (f.id.clone(), f.clone())).collect();
        self.changed();
    }

    pub fn tick(&mut self, folder: &Folder, picked: bool) {
        if picked {
            self.folders.insert(folder.id.clone(), folder.clone());
        } else {
            self.folders.remove(&folder.id);
        }
        self.changed();
    }

    pub fn refresh(&mut self, state: &State) {
        if self.folders.is_empty() {
            return;
        }
        let mut matched = 0;
        for folder in &state.folders {
            if !folder.open && self.folders.get(&folder.id) == Some(folder) {
                matched += 1;
            }
        }
        if matched != self.folders.len() {
            // The watcher can report deletion before the reply that clears the ticks.
            let deletion = self.pending.take().filter(|r| matches!(r, Request::Work(work) if !work.context.dry_run));
            self.replace(state.folders.iter().filter(|f| !f.open && self.has(f)).collect());
            self.pending = deletion;
        }
    }

    fn changed(&mut self) {
        self.unfetched = false;
        self.kinds.retain(|&kind| self.folders.values().any(|f| f.sizes.of(kind) > 0.0));
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.preview = None;
        self.pending = None;
        self.error.clear();
    }

    pub fn choose(&mut self, order: Order, picked: bool) -> Result<(), String> {
        let kind = Kind::ALL.into_iter().find(|&kind| Order::by(kind) == order).ok_or("Choose one kind of file.")?;
        if picked {
            if self.total(kind) <= 0.0 {
                return Err("No files of this kind in the ticked folders.".into());
            }
            self.kinds.insert(kind);
        } else {
            self.kinds.remove(&kind);
        }
        self.changed();
        Ok(())
    }

    fn uncollected(&self) -> usize {
        if !self.kinds.contains(&Kind::Results) {
            return 0;
        }
        self.folders.values().filter(|f| f.unfetched && f.sizes.results > 0.0).count()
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
            jobs: self.folders.keys().cloned().collect(),
            kinds: Kind::ALL.into_iter().filter(|kind| self.kinds.contains(kind)).collect(),
            older_seconds: None,
            unfetched: self.unfetched,
            preview,
        };
        owner_work(action, dry_run)
    }

    pub fn preview(&mut self) -> Result<Next, String> {
        if self.pending.is_some() || self.kinds.is_empty() || self.folders.is_empty() {
            return Err("Choose folders and kinds of files first.".into());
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
                self.replace(vec![]);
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
                {
                    self.number += 1;
                    let count = words::plural(manifest.files.len() as i64, "file");
                    let size = words::size(manifest.bytes as f64 / (1024.0 * 1024.0));
                    let preview = CleanPreview {
                        summary: format!("Would delete {count}, {size}."),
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

    fn total(&self, kind: Kind) -> f64 {
        self.folders.values().map(|f| f.sizes.of(kind)).sum()
    }

    pub fn view(&self, ended: usize) -> Cleaning {
        let count = self.folders.len();
        let uncollected = self.uncollected();
        let kinds = if count == 0 {
            vec![]
        } else {
            Kind::ALL
                .map(|kind| {
                    let size = self.total(kind);
                    CleanChoice {
                        order: Order::by(kind),
                        name: words_for(kind).0.into(),
                        size: if size > 0.0 { words::size(size) } else { "none".into() },
                        picked: self.kinds.contains(&kind),
                        enabled: size > 0.0,
                    }
                })
                .into()
        };
        Cleaning {
            can_tick_all: ended > 0,
            all_ticked: count > 0 && count == ended,
            partly_ticked: count > 0 && count < ended,
            text: if count == 0 {
                "Tick folders to clean them. You can then choose which kinds of files go.".into()
            } else {
                format!("{} ticked.", words::plural(count as i64, "folder"))
            },
            kinds,
            warning: if uncollected == 0 {
                String::new()
            } else {
                format!("Results in {} have not been copied yet.", words::plural(uncollected as i64, "folder"))
            },
            unfetched: self.unfetched,
            can_preview: self.pending.is_none() && !self.kinds.is_empty(),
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
