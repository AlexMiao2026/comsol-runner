mod cleaning;
mod list;
pub use list::{FileLine, FileList, FileOrder};
mod tree;
use std::collections::{HashMap, HashSet};
#[cfg(test)]
mod tests;
use cleaning::Selection;
pub use cleaning::{CleanChoice, CleanPreview, Cleaning};

use crate::shared::{Choice, Next};
use comsolq_shared::files::{self, Folder, Inside, Kind};
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Pixels that a letter in the bar of all kinds needs at most.
const LETTER: f64 = 8.0;

#[derive(Debug, Default)]
pub struct Memory {
    visited: bool,
    suspended: bool,
    list: Option<list::List>,
    open: HashSet<String>,
    /// Search expands paths to matching files until the user folds them.
    folded_matches: HashSet<String>,
    index: HashMap<String, Listing>,
    tick_on_read: HashSet<String>,
    descending: bool,
    project: Option<String>,
    find: String,
    words: Vec<String>,
    pending: std::collections::VecDeque<files::Search>,
    reading: bool,
    order: Order,
    selection: Selection,
}

/// What the owner does on this page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum FilesIntent {
    Layout {
        list: bool,
    },
    By {
        order: FileOrder,
    },
    Step {
        forward: bool,
    },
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
    pub list: Option<FileList>,
    pub storage: crate::shared::Storage,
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
        Kind::Logs => ("Logs", "from jobs and the runner"),
        Kind::Other => ("Other", "recovery, temporary"),
    }
}

#[derive(Debug)]
struct Listing {
    folder: Folder,
    files: Vec<Inside>,
    whole: bool,
    mb: f64,
    message: String,
}

impl Memory {
    pub fn act(&mut self, intent: FilesIntent, state: &State) -> Result<Next, String> {
        match intent {
            FilesIntent::Layout { list } => {
                self.visited = true;
                if list == self.list.is_some() {
                    return Ok(Next::Draw);
                }
                self.list = list.then(list::List::default);
                if list {
                    // Tree requests may contain just paths. Refresh their metadata for the list.
                    self.index.retain(|key, _| self.tick_on_read.contains(key));
                    self.pending.retain(|query| self.tick_on_read.contains(&query.id));
                } else {
                    // A tree can immediately reuse full manifests from the list.
                    let need = state
                        .folders
                        .iter()
                        .filter(|f| {
                            (self.open.contains(&f.id) || !self.matches_folder(f)) && !self.index.contains_key(&f.id)
                        })
                        .cloned()
                        .collect();
                    return Ok(self.load(need));
                }
                return Ok(self.read_list(state));
            }
            FilesIntent::By { order } => {
                self.list.get_or_insert_default().sort(order);
                return Ok(self.read_list(state));
            }
            FilesIntent::Step { forward } => return Ok(self.step(forward, state)),
            FilesIntent::Find { text } => {
                if self.find == text {
                    return Ok(Next::Draw);
                }
                self.folded_matches.clear();
                self.words = text.to_lowercase().split_whitespace().map(str::to_owned).collect();
                self.find = text;
                if let Some(list) = &mut self.list {
                    list.offset = 0;
                    self.pending.clear();
                    self.index.clear();
                    self.filter_selection();
                    return Ok(self.read_list(state));
                }
                self.filter_selection();
                self.pending.clear();
                self.index.retain(|id, list| self.open.contains(id) && list.whole && list.message.is_empty());
                let mut need = Vec::new();
                for f in &state.folders {
                    if !self.words.is_empty() && !files::Search::new(f, &self.words).words.is_empty() {
                        self.index.remove(&f.id);
                        need.push(f.clone());
                    } else if self.open.contains(&f.id) && !self.ready(f) {
                        need.push(f.clone());
                    }
                }
                return Ok(self.load(need));
            }
            FilesIntent::Project { name } => {
                self.project = name;
                self.filter_selection();
                if let Some(list) = &mut self.list {
                    list.offset = 0;
                    return Ok(self.read_list(state));
                }
            }
            FilesIntent::Sort { order } => {
                let next = self.act(FilesIntent::Layout { list: false }, state)?;
                self.descending = if self.order == order && matches!(order, Order::All | Order::Name) {
                    !self.descending
                } else {
                    order != Order::Name
                };
                self.order = order;
                return Ok(next);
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
        let chosen = list.iter().filter(|file| tree::under(&tree::key(f, file), path)).collect::<Vec<_>>();
        self.selection.tick(f, path, picked, &chosen, whole);
    }

    pub fn arrive(&mut self, job: &str, state: &State) -> Next {
        self.list = None;
        self.visited = true;
        self.suspended = false;
        self.open.clear();
        self.folded_matches.clear();
        self.find.clear();
        self.words.clear();
        self.pending.clear();
        self.index.clear();
        self.project = None;
        self.filter_selection();
        self.open.insert(job.into());
        self.load(state.folders.iter().filter(|f| f.id == job).cloned().collect())
    }

    fn load(&mut self, folders: Vec<Folder>) -> Next {
        if folders.is_empty() {
            return Next::Draw;
        }
        let single = self.list.is_none() && folders.len() == 1 && self.pending.is_empty();
        for folder in folders {
            let query = files::Search::new(&folder, &self.words);
            self.index.insert(
                folder.id.clone(),
                Listing {
                    folder,
                    whole: query.words.is_empty(),
                    files: vec![],
                    mb: 0.,
                    message: "Reading files…".into(),
                },
            );
            if single {
                return Next::Ask(files::Request::Inside { folder: query.id }.into());
            }
            self.pending.push_back(query);
        }
        self.next_page()
    }

    /// Return to the command loop between pages. A new search discards unrequested pages.
    pub fn next_page(&mut self) -> Next {
        if self.reading || self.pending.is_empty() {
            return Next::Draw;
        }
        let mut count = 0;
        let mut folders = Vec::new();
        while let Some(query) = self.pending.pop_front() {
            if let Some(list) = self.index.get(&query.id) {
                count += list.folder.files as usize;
                folders.push(query);
                if count >= 6000 || folders.len() >= 128 {
                    break;
                }
            }
        }
        if folders.is_empty() {
            Next::Draw
        } else {
            self.reading = true;
            Next::Ask(files::Request::Index { folders }.into())
        }
    }

    pub(crate) fn reading(&self) -> bool {
        self.reading
    }

    pub(crate) fn refresh(&mut self, state: &State) -> Next {
        self.selection.refresh(state);
        if self.suspended
            || (self.list.is_none() && self.index.is_empty() && self.words.is_empty() && self.open.is_empty())
        {
            return Next::Draw;
        }
        let ids: HashMap<_, _> = state.folders.iter().map(|f| (&f.id, f)).collect();
        self.index.retain(|id, _| ids.contains_key(id));
        self.tick_on_read.retain(|id| ids.contains_key(id));
        if self.list.is_some() {
            self.index.retain(|id, l| ids.get(id).copied() == Some(&l.folder));
            return self.read_list(state);
        }
        let mut need = vec![];
        for f in &state.folders {
            if self.index.get(&f.id).is_some_and(|l| l.folder != *f)
                || (!self.words.is_empty() && !self.index.contains_key(&f.id) && !self.matches_folder(f))
            {
                self.index.remove(&f.id);
                self.tick_on_read.remove(&f.id);
                if self.open.contains(&f.id) || !self.matches_folder(f) {
                    need.push(f.clone());
                }
            }
        }
        self.load(need)
    }

    fn received(&mut self, id: &str, answer: &Answer, files: Option<Vec<Inside>>) {
        let Some(list) = self.index.get_mut(id) else { return };
        if let Some(files) = files {
            list.mb = files.iter().map(|file| file.mb).sum();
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
                    Answer::Inside { folder: id, files } if folder == id => {
                        let Some(list) = self.index.get(folder) else { return true };
                        let query = files::Search::new(&list.folder, &self.words);
                        Some(files.iter().filter(|file| query.accepts(file)).cloned().collect())
                    }
                    _ => None,
                };
                self.received(folder, answer, files);
            }
            Request::Files(files::Request::Index { folders }) => {
                self.reading = false;
                for query in folders {
                    if self
                        .index
                        .get(&query.id)
                        .is_some_and(|list| files::Search::new(&list.folder, &self.words) == *query)
                    {
                        let files = match answer {
                            Answer::Index(index) => index.get(&query.id).cloned(),
                            _ => None,
                        };
                        self.received(&query.id, answer, files);
                    }
                }
            }
            _ => return self.selection.answered(request, answer),
        }
        true
    }

    pub fn view(&self, state: &State) -> FilesView {
        let mut shown: Vec<&Folder> = state.folders.iter().filter(|f| self.fits(f)).collect();
        if self.list.is_none() {
            shown.sort_by(|a, b| {
                let cmp = if self.order == Order::Name {
                    a.name.cmp(&b.name)
                } else {
                    self.order.value(a).total_cmp(&self.order.value(b))
                };
                if self.order == Order::Newest || self.descending { cmp.reverse() } else { cmp }
            });
        }
        let most = shown.iter().flat_map(|f| Kind::ALL.map(|kind| f.sizes.of(kind))).fold(0.0, f64::max);
        let (unfinished, ended): (Vec<&Folder>, Vec<&Folder>) = shown.iter().partition(|f| f.open);
        let rows = |folders: Vec<&Folder>| {
            if self.list.is_some() {
                Vec::new()
            } else {
                folders.into_iter().map(|f| self.row(f, most, state.now)).collect::<Vec<_>>()
            }
        };
        FilesView {
            list: self.list.as_ref().map(|list| self.file_list(&shown, list)),
            storage: crate::shared::Storage::of(shown.iter().copied()),
            total: words::size(state.folders.iter().map(|f| f.sizes.all()).sum()),
            folders: words::plural(shown.len() as i64, "job"),
            sort: self.order,
            descending: self.descending,
            free: free(state),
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
        self.words.is_empty()
            || self
                .index
                .get(&f.id)
                .map_or_else(|| files::Search::new(f, &self.words).words.is_empty(), |list| list.whole)
    }
    fn visible(&self, f: &Folder) -> &[Inside] {
        self.index.get(&f.id).map_or(&[], |l| l.files.as_slice())
    }
    fn count(&self, f: &Folder) -> usize {
        if self.matches_folder(f) { f.files as usize } else { self.visible(f).len() }
    }
    fn mb(&self, f: &Folder) -> f64 {
        if self.matches_folder(f) { f.sizes.all() } else { self.index.get(&f.id).map_or(0., |l| l.mb) }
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
        let (first, shown) = if self.matches_folder(folder) {
            (folder.experiments.values().min(), folder.experiments.len())
        } else {
            let visible = self
                .visible(folder)
                .iter()
                .filter_map(|file| folder.experiment_for(file))
                .collect::<std::collections::BTreeSet<_>>();
            (visible.first().copied(), visible.len())
        };
        let name = match first {
            None => folder.name.clone(),
            Some(first) if shown == 1 => format!("{} · {}", first.display_id, folder.name),
            Some(first) => format!("{} +{} · {}", first.display_id, shown - 1, folder.name),
        };
        FolderRow {
            id: folder.id.clone(),
            ticked: self.count(folder) > 0 && self.selection.count(&folder.id) == self.count(folder),
            mixed: self.selection.count(&folder.id) > 0 && self.selection.count(&folder.id) < self.count(folder),
            hue: folder.id.trim_start_matches('J').parse::<u32>().unwrap_or(0) % 5,
            path: folder.path.clone(),
            count: words::plural(self.count(folder) as i64, "file"),
            selectable: self.count(folder) > 0,
            name,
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

pub(crate) fn free(state: &State) -> String {
    state
        .machines
        .iter()
        .find(|m| m.address.is_none())
        .map_or(String::new(), |m| format!("{} free on {}", words::gb(m.disk), m.name))
}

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
