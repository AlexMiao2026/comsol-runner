//! Global sorting, search and selection require a full index. The default view needs only recent folders.

use super::{Folder, Inside, Kind, Memory, Next, State, tree, words, words_for};
use comsolq_shared::experiment::Experiment;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

const PAGE: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum FileOrder {
    Name,
    Type,
    Project,
    #[default]
    Job,
    Category,
    Size,
    Created,
    Modified,
}

#[derive(Debug)]
pub(super) struct List {
    pub order: FileOrder,
    pub descending: bool,
    pub offset: usize,
}

impl Default for List {
    fn default() -> Self {
        Self { order: FileOrder::Job, descending: true, offset: 0 }
    }
}

impl List {
    pub fn sort(&mut self, order: FileOrder) {
        self.descending = if self.order == order {
            !self.descending
        } else {
            matches!(order, FileOrder::Created | FileOrder::Modified | FileOrder::Size | FileOrder::Job)
        };
        self.order = order;
        self.offset = 0;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct FileList {
    pub order: FileOrder,
    pub descending: bool,
    pub lines: Vec<FileLine>,
    pub position: String,
    pub previous: bool,
    pub next: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct FileLine {
    pub key: String,
    pub path: String,
    pub ticked: bool,
    pub hue: u8,
    pub name: String,
    pub file_type: String,
    pub project: String,
    pub job: String,
    pub category: String,
    pub size: String,
    pub created: String,
    pub modified: String,
}

struct Entry<'a> {
    f: &'a Folder,
    file: &'a Inside,
    order: JobOrder<'a>,
}

type JobOrder<'a> = (Option<&'a Experiment>, usize, &'a str);

fn job_order<'a>(folder: &'a Folder, experiment: Option<&'a Experiment>) -> JobOrder<'a> {
    (experiment, folder.id.len(), &folder.id)
}

fn name(file: &Inside) -> &str {
    file.name.rsplit('/').next().unwrap_or_default()
}
fn extension(file: &Inside) -> &str {
    std::path::Path::new(name(file)).extension().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("File")
}

impl Entry<'_> {
    fn compare(&self, other: &Self, list: &List) -> Ordering {
        let (a, b) = (self.file, other.file);
        let direction = |cmp: Ordering| if list.descending { cmp.reverse() } else { cmp };
        let times = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => direction(a.total_cmp(&b)),
            _ => b.is_some().cmp(&a.is_some()),
        };
        let job = self.order.cmp(&other.order);
        let primary = match list.order {
            FileOrder::Name => direction(name(a).cmp(name(b))),
            FileOrder::Type => direction(extension(a).cmp(extension(b))),
            FileOrder::Project => direction(self.f.project.cmp(&other.f.project)),
            FileOrder::Job => direction(job),
            FileOrder::Category => direction(a.category.id().cmp(b.category.id())),
            FileOrder::Size => direction(a.mb.total_cmp(&b.mb)),
            FileOrder::Created => times(a.created_at, b.created_at),
            FileOrder::Modified => times(a.modified_at, b.modified_at),
        };
        primary.then(job).then_with(|| a.category.id().cmp(b.category.id())).then_with(|| a.name.cmp(&b.name))
    }
    fn line(&self, memory: &Memory) -> FileLine {
        let key = tree::key(self.f, self.file);
        let stamp = |time: Option<f64>| time.map_or_else(|| "—".into(), words::stamp);
        let kind = self.file.category;
        FileLine {
            path: tree::absolute(self.f, &key),
            ticked: memory.selection.checked(&key),
            key,
            hue: Kind::ALL.iter().position(|k| *k == kind).unwrap() as u8,
            name: name(self.file).into(),
            file_type: extension(self.file).to_uppercase(),
            project: self.f.project.clone(),
            job: self.f.experiment_for(self.file).map_or(&self.f.id, |e| &e.display_id).clone(),
            category: words_for(kind).0.into(),
            size: words::size(self.file.mb),
            created: stamp(self.file.created_at),
            modified: stamp(self.file.modified_at),
        }
    }
}

impl Memory {
    /// Selections own their paths so closing the page can free the manifest.
    pub(crate) fn leave(&mut self) {
        if self.list.is_some() && self.tick_on_read.is_empty() {
            self.suspended = true;
            self.index = Default::default();
            self.pending = Default::default();
        }
    }

    pub(crate) fn enter(&mut self, state: &State) -> Next {
        self.suspended = false;
        if !self.visited {
            self.visited = true;
            self.list = Some(List::default());
        }
        self.read_list(state)
    }
    pub(super) fn step(&mut self, forward: bool, state: &State) -> Next {
        if let Some(list) = &mut self.list {
            list.offset = if forward { list.offset.saturating_add(PAGE) } else { list.offset.saturating_sub(PAGE) };
        }
        self.read_list(state)
    }
    pub(super) fn read_list(&mut self, state: &State) -> Next {
        if self.suspended {
            return Next::Draw;
        }
        let Some(list) = &self.list else { return Next::Draw };
        let mut need = Vec::new();
        let mut count = 0;
        let mut eligible = state
            .folders
            .iter()
            .filter(|f| f.files > 0 && self.project.as_ref().is_none_or(|p| *p == f.project))
            .map(|f| {
                let low = job_order(f, f.experiments.values().min());
                let high = job_order(f, f.experiments.values().max());
                if list.descending { (f, high, low) } else { (f, low, high) }
            })
            .collect::<Vec<_>>();
        // Stop once even the first member of the next batch falls beyond the page.
        let by_folder = list.order == FileOrder::Job && self.words.is_empty();
        let compare = |a: JobOrder, b: JobOrder| if list.descending { b.cmp(&a) } else { a.cmp(&b) };
        if by_folder {
            eligible.sort_by(|a, b| compare(a.1, b.1));
        }
        let mut bound = None;
        for (f, first, last) in eligible {
            if by_folder && count >= list.offset.saturating_add(PAGE) {
                if bound.is_some_and(|end| compare(end, first).is_lt()) {
                    break;
                }
            } else if bound.is_none_or(|end| compare(end, last).is_lt()) {
                bound = Some(last);
            }
            if !self.index.contains_key(&f.id) {
                need.push(f.clone());
            }
            count += f.files as usize;
        }
        self.load(need)
    }

    pub(super) fn file_list(&self, shown: &[&Folder], list: &List) -> FileList {
        let total: usize = shown.iter().map(|f| self.count(f)).sum();
        let start = list.offset.min(total.saturating_sub(1) / PAGE * PAGE);
        let mut entries = Vec::new();
        let mut message = String::new();
        for &f in shown {
            if let Some(data) = self.index.get(&f.id) {
                if !data.message.is_empty() {
                    message.clone_from(&data.message);
                }
                // Shared originals keep their J label and sort next to the first member.
                let first = f.experiments.values().min();
                entries.extend(data.files.iter().map(|file| Entry {
                    f,
                    file,
                    order: job_order(f, f.experiment_for(file).or(first)),
                }));
            }
        }
        let compare = |a: &Entry, b: &Entry| a.compare(b, list);
        let end = (start + PAGE).min(entries.len());
        if end < entries.len() {
            entries.select_nth_unstable_by(end, compare);
        }
        entries.truncate(end);
        let page = if start < end {
            if start > 0 {
                entries.select_nth_unstable_by(start, compare);
            }
            &mut entries[start..]
        } else {
            &mut []
        };
        page.sort_unstable_by(compare);
        let lines = page.iter().map(|e| e.line(self)).collect();
        if self.reading || !self.pending.is_empty() {
            message = "Reading files…".into();
        }
        if total == 0 && message.is_empty() {
            message = "No matching files.".into();
        }
        let position =
            if start < end { format!("{}–{end} of {total}", start + 1) } else { words::plural(total as i64, "file") };
        FileList {
            order: list.order,
            descending: list.descending,
            lines,
            position,
            previous: start > 0,
            next: end < total && message.is_empty(),
            message,
        }
    }
}
