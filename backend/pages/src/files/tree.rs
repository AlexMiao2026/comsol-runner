//! Project the visible manifest onto the expanded branches. Paths are taken from the queue host.
use super::{Contents, File, Folder, Inside, Kind, KindFiles, Memory, words};
use std::collections::BTreeMap;

pub fn key(folder: &Folder, file: &Inside) -> String {
    format!("{}/{}/{}", folder.id, file.category.id(), file.name)
}

pub fn under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub fn absolute(folder: &Folder, key: &str) -> String {
    let suffix = &key[folder.id.len()..];
    let suffix = if folder.path.contains('\\') { suffix.replace('/', "\\") } else { suffix.into() };
    format!("{}{suffix}", folder.path)
}

impl Memory {
    pub(super) fn expanded(&self, folder: &Folder, key: &str, depth: u32) -> bool {
        if self.matches_folder(folder) {
            (depth == 1) ^ self.open.contains(key)
        } else {
            !self.folded_matches.contains(key)
        }
    }

    pub(super) fn contents(&self, folder: &Folder) -> Contents {
        let visible = self.visible(folder);
        let kinds = Kind::ALL
            .into_iter()
            .enumerate()
            .map(|(hue, kind)| {
                let marked = self.selection.marked(folder, kind) > 0.0;
                let mut branches: BTreeMap<String, (usize, usize, f64)> = BTreeMap::new();
                let mut files = vec![];
                let mut folded = vec![];
                for file in visible.iter().filter(|file| file.category == kind) {
                    let key = key(folder, file);
                    let picked = self.selection.checked(&key) as usize;
                    for end in key.match_indices('/').skip(1).map(|(i, _)| i).chain([key.len()]) {
                        let entry = branches.entry(key[..end].to_string()).or_default();
                        entry.0 += 1;
                        entry.1 += picked;
                        entry.2 += file.mb;
                    }
                }
                for (key, (n, checked, mb)) in &branches {
                    if folded.iter().any(|p: &String| under(key, p)) {
                        continue;
                    }
                    let directory = branches.range(format!("{key}/")..).next().is_some_and(|(p, _)| under(p, key));
                    let depth = key.matches('/').count() as u32;
                    let expanded = directory && self.expanded(folder, key, depth);
                    if directory && !expanded {
                        folded.push(key.clone());
                    }
                    let label = key.rsplit('/').next().unwrap();
                    files.push(File {
                        key: key.clone(),
                        path: absolute(folder, key),
                        label: if directory
                            && depth == 2
                            && let Some(e) = folder.experiments.get(label)
                        {
                            format!("{} · {label}", e.display_id)
                        } else {
                            label.into()
                        },
                        count: if directory { words::plural(*n as i64, "file") } else { String::new() },
                        depth,
                        directory,
                        expanded,
                        mixed: *checked > 0 && checked < n,
                        ticked: checked == n,
                        hue: hue as u32,
                        name: key.splitn(3, '/').nth(2).unwrap_or(label).into(),
                        size: words::size(*mb),
                    });
                }
                KindFiles { marked, files }
            })
            .collect();
        Contents {
            path: folder.path.clone(),
            kinds,
            message: self.index.get(&folder.id).map(|l| l.message.clone()).unwrap_or_default(),
        }
    }
}
