//! The page Files: a row for each folder with the size of every kind of file.

mod cleaning;
#[cfg(test)]
mod tests;
use cleaning::Selection;
pub use cleaning::{CleanChoice, CleanPreview, Cleaning};

use crate::shared::{Choice, Next, matches};
use comsolq_shared::files::{self, Folder, Inside, Kind};
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Pixels that a letter in the bar of all kinds needs at most.
const LETTER: f64 = 8.0;

/// What the window remembers of this page.
#[derive(Debug, Default)]
pub struct Memory {
    open: Option<Folder>,
    /// The files in the open folder, once the engine has sent them.
    inside: Vec<Inside>,
    inside_message: String,
    project: Option<String>,
    find: String,
    order: Order,
    selection: Selection,
}

/// What the owner does on this page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum FilesIntent {
    Find {
        text: String,
    },
    /// Show only the folders of this project, or with no name those of all.
    Project {
        name: Option<String>,
    },
    Sort {
        order: Order,
    },
    /// Open a folder on the page. The same one again closes it.
    Open {
        folder: String,
    },
    /// Show it in the Explorer or Finder.
    Reveal {
        folder: String,
    },
    Tick {
        folder: String,
        picked: bool,
    },
    TickAll {
        picked: bool,
    },
    Kind {
        order: Order,
        picked: bool,
    },
    Unfetched {
        include: bool,
    },
    Preview,
    Delete {
        confirmation: String,
    },
}

/// What stands on top: the newest folder, or the one with the most of a kind or of all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Order {
    #[default]
    Newest,
    Original,
    Results,
    Model,
    Logs,
    Other,
    All,
}

impl Order {
    fn by(kind: Kind) -> Self {
        match kind {
            Kind::Original => Self::Original,
            Kind::Results => Self::Results,
            Kind::Model => Self::Model,
            Kind::Logs => Self::Logs,
            Kind::Other => Self::Other,
        }
    }

    fn value(self, folder: &Folder) -> f64 {
        match self {
            Self::Newest => folder.ended_at,
            Self::Original => folder.sizes.original,
            Self::Results => folder.sizes.results,
            Self::Model => folder.sizes.model,
            Self::Logs => folder.sizes.logs,
            Self::Other => folder.sizes.other,
            Self::All => folder.sizes.all(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct FilesView {
    /// The size of everything, and in how many folders.
    pub total: String,
    pub folders: String,
    pub free: String,
    pub find: String,
    /// The first one means all projects.
    pub projects: Vec<Choice>,
    /// What the head of the first column says. It puts the newest on top.
    pub head: String,
    pub newest_first: bool,
    /// One for each kind, then one for all of them.
    pub columns: Vec<Column>,
    pub rows: Vec<FolderRow>,
    /// Folders of jobs that have not ended, and what stands above them.
    pub unfinished: Vec<FolderRow>,
    pub unfinished_head: String,
    /// Why there are no rows, if there are none.
    pub nothing: String,
    pub cleaning: Cleaning,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Column {
    /// What a click on its head puts on top.
    pub order: Order,
    pub name: String,
    pub about: String,
    pub size: String,
    /// Its part of everything, from 0 to 1, and in words.
    pub share: f64,
    pub share_text: String,
    /// The bar has to be this many pixels wide for the words.
    pub share_room: f64,
    pub sorted: bool,
    /// The part of this kind marked for cleaning.
    pub marked: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct FolderRow {
    pub id: String,
    pub ticked: bool,
    pub selectable: bool,
    pub name: String,
    pub about: String,
    /// In the order of the columns.
    pub sizes: Vec<Size>,
    pub all: String,
    /// Only of the open one.
    pub inside: Option<Contents>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Size {
    pub marked: bool,
    /// Empty: there is nothing of this kind.
    pub text: String,
    /// Its part of the largest size on the page, from 0 to 1.
    pub part: f64,
}

/// The files of a folder, below the column of their kind.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Contents {
    pub path: String,
    pub kinds: Vec<KindFiles>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct KindFiles {
    pub marked: bool,
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct File {
    pub name: String,
    /// How many runs have one of this name, if several do.
    pub times: String,
    pub size: String,
}

fn words_for(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Original => ("Original", "scripts, models, input"),
        Kind::Results => ("Results", "tables and pictures"),
        Kind::Model => ("Solved models", ".mph with the solution"),
        Kind::Logs => ("Logs", "of COMSOL and the runner"),
        Kind::Other => ("Other", "recovery, temporary"),
    }
}

impl Memory {
    pub fn act(&mut self, intent: FilesIntent, state: &State) -> Result<Next, String> {
        match intent {
            FilesIntent::Find { text } => {
                self.find = text;
                self.filter_selection(state);
            }
            FilesIntent::Project { name } => {
                self.project = name;
                self.filter_selection(state);
            }
            FilesIntent::Sort { order } => self.order = order,
            FilesIntent::Open { folder } if self.open.as_ref().is_some_and(|f| f.id == folder) => self.close(),
            FilesIntent::Open { folder } => {
                let found = state.folders.iter().find(|f| f.id == folder).ok_or("This folder is gone.")?;
                return Ok(self.open(found));
            }
            FilesIntent::Reveal { folder } => reveal(state, &folder)?,
            FilesIntent::Tick { folder, picked } => {
                let folder = state
                    .folders
                    .iter()
                    .find(|f| f.id == folder && !f.open && self.fits(f))
                    .ok_or("Choose a finished folder on this page.")?;
                self.selection.tick(folder, picked);
            }
            FilesIntent::TickAll { picked } => {
                let folders = state.folders.iter().filter(|f| picked && !f.open && self.fits(f)).collect();
                self.selection.replace(folders);
            }
            FilesIntent::Kind { order, picked } => self.selection.choose(order, picked)?,
            FilesIntent::Unfetched { include } => self.selection.include_unfetched(include)?,
            FilesIntent::Preview => return self.selection.preview(),
            FilesIntent::Delete { confirmation } => {
                self.selection.refresh(state);
                return self.selection.delete(&confirmation);
            }
        }
        Ok(Next::Draw)
    }

    /// Another page leads to the folder of this job.
    pub fn arrive(&mut self, job: &str, state: &State) -> Next {
        self.close();
        self.find.clear();
        self.project = None;
        self.selection.replace(vec![]);
        state.folders.iter().find(|f| f.id == job).map_or(Next::Draw, |f| self.open(f))
    }

    fn close(&mut self) {
        self.open = None;
        self.inside.clear();
        self.inside_message.clear();
    }

    fn open(&mut self, folder: &Folder) -> Next {
        self.open = Some(folder.clone());
        self.inside.clear();
        self.inside_message = "Reading files…".into();
        Next::Ask(files::Request::Inside { folder: folder.id.clone() }.into())
    }

    pub(crate) fn refresh(&mut self, state: &State) -> Next {
        self.selection.refresh(state);
        if let Some(open) = &self.open {
            match state.folders.iter().find(|f| f.id == open.id) {
                Some(folder) if folder != open => return self.open(folder),
                None => self.close(),
                _ => {}
            }
        }
        Next::Draw
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        let Request::Files(files::Request::Inside { folder }) = request else {
            return self.selection.answered(request, answer);
        };
        if self.open.as_ref().is_some_and(|f| f.id == *folder) {
            match answer {
                Answer::Inside { folder: id, files } if id == folder => {
                    self.inside.clone_from(files);
                    self.inside_message.clear();
                }
                Answer::Refused { message } => self.inside_message.clone_from(message),
                _ => self.inside_message = "Could not read these files.".into(),
            }
        }
        true
    }

    pub fn view(&self, state: &State) -> FilesView {
        let mut shown: Vec<&Folder> = state.folders.iter().filter(|f| self.fits(f)).collect();
        shown.sort_by(|a, b| self.order.value(b).total_cmp(&self.order.value(a)));
        let most = shown.iter().flat_map(|f| Kind::ALL.map(|kind| f.sizes.of(kind))).fold(0.0, f64::max);
        let (unfinished, ended): (Vec<&Folder>, Vec<&Folder>) = shown.iter().partition(|f| f.open);
        let rows =
            |folders: Vec<&Folder>| folders.into_iter().map(|f| self.row(f, most, state.now)).collect::<Vec<_>>();
        FilesView {
            total: words::size(state.folders.iter().map(|f| f.sizes.all()).sum()),
            folders: words::plural(state.folders.len() as i64, "folder"),
            free: state
                .machines
                .iter()
                .find(|m| m.address.is_none())
                .map_or(String::new(), |m| format!("{} free on {}", words::gb(m.disk), m.name)),
            find: self.find.clone(),
            projects: [Choice { name: "All projects".into(), picked: self.project.is_none() }]
                .into_iter()
                .chain(
                    state.projects.iter().map(|p| Choice { name: p.clone(), picked: self.project.as_ref() == Some(p) }),
                )
                .collect(),
            head: if self.order == Order::Newest { "Folder, newest first" } else { "Folder" }.into(),
            newest_first: self.order == Order::Newest,
            columns: self.columns(&shown),
            cleaning: self.selection.view(ended.len()),
            nothing: match () {
                () if !shown.is_empty() => "",
                () if state.folders.is_empty() => "No folders yet. Every job gets one when it is handed in.",
                () => "No folder matches.",
            }
            .into(),
            unfinished_head: if unfinished.is_empty() { "" } else { "Not finished yet, these stay as they are" }.into(),
            rows: rows(ended),
            unfinished: rows(unfinished),
        }
    }

    fn fits(&self, folder: &Folder) -> bool {
        self.project.as_ref().is_none_or(|project| folder.project == *project)
            && matches(&self.find, &[&*folder.id, &folder.name, &folder.project, &folder.agent].join(" "))
    }

    fn filter_selection(&mut self, state: &State) {
        let kept = state.folders.iter().filter(|f| !f.open && self.fits(f) && self.selection.has(f)).collect();
        self.selection.replace(kept);
    }

    fn columns(&self, shown: &[&Folder]) -> Vec<Column> {
        let whole: f64 = shown.iter().map(|f| f.sizes.all()).sum();
        let column = |order: Order, (name, about): (&str, &str), mb: f64, marked: f64| {
            let share = if whole > 0.0 { mb / whole } else { 0.0 };
            let share_text = format!("{name} {}%", (share * 100.0).round());
            Column {
                order,
                name: name.into(),
                about: about.into(),
                size: words::size(mb),
                share,
                share_room: share_text.len() as f64 * LETTER,
                share_text,
                sorted: self.order == order,
                marked: if mb > 0.0 { marked / mb } else { 0.0 },
            }
        };
        let kinds = Kind::ALL.map(|kind| {
            let marked = shown.iter().filter(|f| self.selection.marked(f, kind)).map(|f| f.sizes.of(kind)).sum();
            column(Order::by(kind), words_for(kind), shown.iter().map(|f| f.sizes.of(kind)).sum(), marked)
        });
        kinds.into_iter().chain([column(Order::All, ("All", ""), whole, 0.0)]).collect()
    }

    fn row(&self, folder: &Folder, most: f64, now: f64) -> FolderRow {
        let runs = if folder.runs > 1 { words::plural(folder.runs, "run") } else { String::new() };
        let ended = if folder.open { String::new() } else { words::moment(folder.ended_at, now) };
        FolderRow {
            id: folder.id.clone(),
            ticked: self.selection.has(folder),
            selectable: !folder.open,
            name: folder.name.clone(),
            about: [&*folder.id, &runs, &folder.project, &ended]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            sizes: Kind::ALL
                .map(|kind| {
                    let mb = folder.sizes.of(kind);
                    Size {
                        marked: self.selection.marked(folder, kind),
                        text: if mb > 0.0 { words::size(mb) } else { String::new() },
                        part: if most > 0.0 { mb / most } else { 0.0 },
                    }
                })
                .into(),
            all: words::size(folder.sizes.all()),
            inside: self.open.as_ref().filter(|f| f.id == folder.id).map(|_| self.contents(folder)),
        }
    }

    fn contents(&self, folder: &Folder) -> Contents {
        let files = |kind| {
            let mut files: Vec<&Inside> = self.inside.iter().filter(|file| file.category == kind).collect();
            files.sort_by(|a, b| b.mb.total_cmp(&a.mb));
            let file = |file: &Inside| File {
                name: file.name.clone(),
                times: if file.times > 1 { format!("× {}", file.times) } else { String::new() },
                size: words::size(file.mb),
            };
            KindFiles { marked: self.selection.marked(folder, kind), files: files.into_iter().map(file).collect() }
        };
        Contents { path: folder.path.clone(), kinds: Kind::ALL.map(files).into(), message: self.inside_message.clone() }
    }
}

/// Shows a folder in the Explorer or Finder.
fn reveal(state: &State, folder: &str) -> Result<(), String> {
    let path =
        state.folders.iter().find(|f| f.id == folder).map(|f| Path::new(&f.path)).ok_or("This folder is gone.")?;
    if !path.is_dir() {
        return Err(format!("{} is not on this computer.", path.display()));
    }
    let program = if cfg!(windows) { "explorer" } else { "open" };
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(drop)
        .map_err(|error| format!("{} could not be opened: {error}.", path.display()))
}
