//! The page Files: a row for each folder with the size of every kind of file.

mod cleaning;
mod tree;
use std::collections::{HashMap, HashSet};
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
    open: HashSet<String>,
    /// Search expands paths to matching files until the user folds them.
    folded_matches: HashSet<String>,
    index: HashMap<String, Listing>,
    tick_on_read: HashSet<String>,
    descending: bool,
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
    Cancel,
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
    Name,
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
            Self::Name | Self::Newest => folder.ended_at,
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
    pub sort: Order,
    pub descending: bool,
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
    pub mixed: bool,
    pub count: String,
    pub path: String,
    pub hue: u32,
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
    pub key: String,
    pub path: String,
    pub label: String,
    pub count: String,
    pub depth: u32,
    pub directory: bool,
    pub expanded: bool,
    pub mixed: bool,
    pub ticked: bool,
    pub hue: u32,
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

#[derive(Debug)]
struct Listing {
    folder: Folder,
    files: Vec<Inside>,
    message: String,
}

impl Memory {
    pub fn act(&mut self, intent: FilesIntent, state: &State) -> Result<Next, String> {
        match intent {
            FilesIntent::Find { text } => {
                if self.find != text {
                    self.folded_matches.clear();
                }
                self.find = text;
                self.filter_selection();
                if !self.find.trim().is_empty() {
                    return Ok(
                        self.load(state.folders.iter().filter(|f| !self.index.contains_key(&f.id)).cloned().collect())
                    );
                }
            }
            FilesIntent::Project { name } => {
                self.project = name;
                self.filter_selection();
            }
            FilesIntent::Sort { order } => {
                self.descending = if self.order == order && matches!(order, Order::All | Order::Name) {
                    !self.descending
                } else {
                    order != Order::Name
                };
                self.order = order;
            }
            FilesIntent::Open { folder } => {
                let found = self.resolve(state, &folder)?;
                if !self.matches_folder(found) {
                    if !self.folded_matches.remove(&folder) {
                        self.folded_matches.insert(folder);
                    }
                    return Ok(Next::Draw);
                }
                if !self.open.remove(&folder) {
                    self.open.insert(folder.clone());
                    if folder == found.id && !self.ready(found) {
                        return Ok(self.load(vec![found.clone()]));
                    }
                }
            }
            FilesIntent::Reveal { folder } => {
                let found = self.resolve(state, &folder)?;
                reveal(Path::new(&tree::absolute(found, &folder)))?;
            }
            FilesIntent::Tick { folder, picked } => {
                let found = self.resolve(state, &folder)?;
                if !self.fits(found) {
                    return Err("Choose a visible folder.".into());
                }
                if !self.ready(found) {
                    if !picked {
                        self.tick_on_read.remove(&found.id);
                        return Ok(Next::Draw);
                    }
                    self.tick_on_read.insert(found.id.clone());
                    return Ok(self.load(vec![found.clone()]));
                }
                self.tick(found, &folder, picked);
            }
            FilesIntent::TickAll { picked } => {
                self.filter_selection();
                if picked {
                    let mut need = vec![];
                    for f in &state.folders {
                        if f.open || !self.fits(f) || f.files == 0 {
                            continue;
                        }
                        if self.ready(f) {
                            self.tick(f, &f.id, true);
                        } else {
                            self.tick_on_read.insert(f.id.clone());
                            need.push(f.clone());
                        }
                    }
                    return Ok(self.load(need));
                }
            }
            FilesIntent::Kind { order, picked } => self.selection.choose(order, picked)?,
            FilesIntent::Unfetched { include } => self.selection.include_unfetched(include)?,
            FilesIntent::Cancel => self.selection.invalidate(),
            FilesIntent::Preview => {
                if !self.tick_on_read.is_empty() {
                    return Err("Still reading files.".into());
                }
                self.selection.refresh(state);
                return self.selection.preview();
            }
            FilesIntent::Delete { confirmation } => {
                self.selection.refresh(state);
                return self.selection.delete(&confirmation);
            }
        }
        Ok(Next::Draw)
    }

    fn ready(&self, f: &Folder) -> bool {
        self.index.get(&f.id).is_some_and(|l| l.folder == *f && l.message.is_empty())
    }

    fn resolve<'a>(&self, state: &'a State, key: &str) -> Result<&'a Folder, String> {
        let id = key.split('/').next().unwrap();
        let f = state.folders.iter().find(|f| f.id == id).ok_or("This folder is gone.")?;
        if id == key
            || (files::valid_path(key)
                && self.ready(f)
                && self.visible(f).iter().any(|file| tree::under(&tree::key(f, file), key)))
        {
            Ok(f)
        } else {
            Err("This path is no longer listed.".into())
        }
    }

    fn tick(&mut self, f: &Folder, path: &str, picked: bool) {
        let whole = self.matches_folder(f);
        let list = &self.index[&f.id].files;
        let chosen = list
            .iter()
            .filter(|file| (whole || self.matches_file(f, file)) && tree::under(&tree::key(f, file), path))
            .collect::<Vec<_>>();
        self.selection.tick(f, path, picked, &chosen, whole);
    }

    pub fn arrive(&mut self, job: &str, state: &State) -> Next {
        self.open.clear();
        self.folded_matches.clear();
        self.find.clear();
        self.project = None;
        self.filter_selection();
        self.open.insert(job.into());
        self.load(state.folders.iter().filter(|f| f.id == job).cloned().collect())
    }

    fn load(&mut self, folders: Vec<Folder>) -> Next {
        if folders.is_empty() {
            return Next::Draw;
        }
        let mut ids = vec![];
        for folder in folders {
            ids.push(folder.id.clone());
            self.index.insert(folder.id.clone(), Listing { folder, files: vec![], message: "Reading files…".into() });
        }
        if ids.len() == 1 {
            Next::Ask(files::Request::Inside { folder: ids.remove(0) }.into())
        } else {
            let folders =
                self.index.iter().filter(|(_, l)| l.message == "Reading files…").map(|(id, _)| id.clone()).collect();
            Next::Ask(files::Request::Index { folders }.into())
        }
    }

    pub(crate) fn refresh(&mut self, state: &State) -> Next {
        self.selection.refresh(state);
        let mut need = vec![];
        for f in &state.folders {
            if self.index.get(&f.id).is_some_and(|l| l.folder != *f)
                || (!self.find.is_empty() && !self.index.contains_key(&f.id))
            {
                self.index.remove(&f.id);
                self.tick_on_read.remove(&f.id);
                if self.open.contains(&f.id) || !self.find.is_empty() {
                    need.push(f.clone());
                }
            }
        }
        self.load(need)
    }

    fn received(&mut self, id: &str, answer: &Answer, files: Option<Vec<Inside>>) {
        let Some(list) = self.index.get_mut(id) else { return };
        if let Some(files) = files {
            list.files = files;
            list.message.clear();
            let folder = list.folder.clone();
            if self.tick_on_read.remove(id) {
                self.tick(&folder, id, true);
            }
        } else {
            self.tick_on_read.remove(id);
            list.message = if let Answer::Refused { message } = answer {
                message.clone()
            } else {
                "Could not read these files.".into()
            };
        }
    }

    pub fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        match request {
            Request::Files(files::Request::Inside { folder }) => {
                let files = match answer {
                    Answer::Inside { folder: id, files } if folder == id => Some(files.clone()),
                    _ => None,
                };
                self.received(folder, answer, files);
            }
            Request::Files(files::Request::Index { folders }) => {
                let mut index: HashMap<String, Vec<Inside>> = match answer {
                    Answer::Report(r) => HashMap::deserialize(&r.data).unwrap_or_default(),
                    _ => HashMap::new(),
                };
                for id in folders {
                    self.received(id, answer, index.remove(id));
                }
            }
            _ => return self.selection.answered(request, answer),
        }
        true
    }

    pub fn view(&self, state: &State) -> FilesView {
        let mut shown: Vec<&Folder> = state.folders.iter().filter(|f| self.fits(f)).collect();
        shown.sort_by(|a, b| {
            let cmp = if self.order == Order::Name {
                a.name.cmp(&b.name)
            } else {
                self.order.value(a).total_cmp(&self.order.value(b))
            };
            if self.order == Order::Newest || self.descending { cmp.reverse() } else { cmp }
        });
        let most = shown.iter().flat_map(|f| Kind::ALL.map(|kind| f.sizes.of(kind))).fold(0.0, f64::max);
        let (unfinished, ended): (Vec<&Folder>, Vec<&Folder>) = shown.iter().partition(|f| f.open);
        let rows =
            |folders: Vec<&Folder>| folders.into_iter().map(|f| self.row(f, most, state.now)).collect::<Vec<_>>();
        FilesView {
            total: words::size(state.folders.iter().map(|f| f.sizes.all()).sum()),
            folders: words::plural(shown.len() as i64, "job"),
            sort: self.order,
            descending: self.descending,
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
            cleaning: self.selection.view(
                ended.iter().map(|f| self.count(f)).sum(),
                ended.iter().map(|f| self.selection.count(&f.id)).sum(),
                shown.iter().map(|f| self.count(f)).sum(),
                shown.iter().map(|f| self.mb(f)).sum(),
            ),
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

    fn matches_folder(&self, f: &Folder) -> bool {
        self.find.trim().is_empty() || matches(&self.find, &format!("{} {} {} {}", f.id, f.name, f.project, f.agent))
    }
    fn matches_file(&self, f: &Folder, file: &Inside) -> bool {
        matches(&self.find, &format!("{} {} {} {}", tree::key(f, file), f.name, f.project, f.agent))
    }
    fn visible<'a>(&'a self, f: &Folder) -> Vec<&'a Inside> {
        let whole = self.matches_folder(f);
        self.index
            .get(&f.id)
            .into_iter()
            .flat_map(|l| &l.files)
            .filter(|file| whole || self.matches_file(f, file))
            .collect()
    }
    fn count(&self, f: &Folder) -> usize {
        if self.matches_folder(f) { f.files as usize } else { self.visible(f).len() }
    }
    fn mb(&self, f: &Folder) -> f64 {
        if self.matches_folder(f) { f.sizes.all() } else { self.visible(f).iter().map(|f| f.mb).sum() }
    }
    fn fits(&self, f: &Folder) -> bool {
        self.project.as_ref().is_none_or(|project| f.project == *project)
            && (self.matches_folder(f) || !self.visible(f).is_empty())
    }
    fn filter_selection(&mut self) {
        self.selection.clear();
        self.tick_on_read.clear();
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
            let marked = shown.iter().map(|f| self.selection.marked(f, kind)).sum();
            column(Order::by(kind), words_for(kind), shown.iter().map(|f| f.sizes.of(kind)).sum(), marked)
        });
        kinds.into_iter().chain([column(Order::All, ("All", ""), whole, 0.0)]).collect()
    }

    fn row(&self, folder: &Folder, most: f64, now: f64) -> FolderRow {
        let runs = if folder.runs > 1 { words::plural(folder.runs, "run") } else { String::new() };
        let ended = if folder.open { String::new() } else { words::moment(folder.ended_at, now) };
        FolderRow {
            id: folder.id.clone(),
            ticked: self.count(folder) > 0 && self.selection.count(&folder.id) == self.count(folder),
            mixed: self.selection.count(&folder.id) > 0 && self.selection.count(&folder.id) < self.count(folder),
            hue: folder.id.trim_start_matches('J').parse::<u32>().unwrap_or(0) % 5,
            path: folder.path.clone(),
            count: words::plural(self.count(folder) as i64, "file"),
            selectable: self.count(folder) > 0,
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
                        marked: self.selection.marked(folder, kind) > 0.0,
                        text: if mb > 0.0 { words::size(mb) } else { String::new() },
                        part: if most > 0.0 { mb / most } else { 0.0 },
                    }
                })
                .into(),
            all: words::size(self.mb(folder)),
            inside: self.expanded(folder, &folder.id, 0).then(|| self.contents(folder)),
        }
    }
}

/// Shows a folder in the Explorer or Finder.
fn reveal(path: &Path) -> Result<(), String> {
    let path = if path.is_file() { path.parent().unwrap_or(path) } else { path };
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
