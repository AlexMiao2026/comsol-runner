//! Stage every copy on the target volume. Publish only after all conflicts have been checked.

use super::paths::{self, Restored, Stamp};
use super::work::{Entry, Run};
use crate::shared::{Result, job_folder, now};
use comsolq_shared::connection;
use rusqlite::{Connection, Transaction, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(PartialEq)]
pub(super) struct Destination {
    pub folder: PathBuf,
    replace: bool,
    storage: BTreeSet<PathBuf>,
}

fn key(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.trim_start_matches(r"\\?\").to_lowercase())
}

impl Destination {
    pub fn new(db: &Connection, to: &str, replace: bool) -> Result<Self> {
        let mut storage: BTreeSet<_> = db
            .prepare_cached(
                "SELECT job_folder FROM machine WHERE address IS NULL UNION
             SELECT substr(s.folder,1,length(s.folder)-length('J'||s.id)) FROM submission s",
            )?
            .query_map([], |r| Ok(key(Path::new(&r.get::<_, String>(0)?))))?
            .collect::<rusqlite::Result<_>>()?;
        storage.insert(key(&std::path::absolute(connection::home())?));
        Ok(Self { folder: to.into(), replace, storage })
    }

    pub fn helper(to: String, replace: bool) -> Result<Self> {
        let storage = [connection::home(), job_folder()]
            .into_iter()
            .map(|folder| std::path::absolute(folder).map(|p| key(&p)))
            .collect::<std::io::Result<_>>()?;
        Ok(Self { folder: to.into(), replace, storage })
    }

    pub fn copy(&self, name: &str, dry: bool, destinations: &mut HashSet<PathBuf>) -> Result<Copy> {
        let path = self.folder.join(name.split('/').collect::<PathBuf>());
        let existing = paths::directory(paths::parent(&path)?)?.to_owned();
        let full = key(&existing.canonicalize()?.join(path.strip_prefix(&existing)?));
        if self.storage.iter().any(|root| full.starts_with(root) || key(&path).starts_with(root)) {
            return Err(format!("Choose a destination outside the runner's folders: {}.", path.display()).into());
        }
        if !destinations.insert(full) {
            return Err(format!("Two files would go to {}. Fetch them separately.", path.display()).into());
        }
        let current = paths::open(&path)?;
        let old = current.as_ref().map(|(_, stamp)| *stamp);
        let mut copy = Copy {
            path,
            old,
            current: current.map(|(file, _)| file),
            replace: self.replace,
            output: None,
            ready: None,
        };
        if !dry {
            let temp = tempfile::Builder::new().prefix(".fetch-").tempfile_in(existing)?;
            let (_, stamp) = paths::open(temp.path())?.ok_or("The staged copy disappeared.")?;
            let (file, path) = temp.keep()?;
            copy.output = Some(file);
            copy.ready = Some((path, stamp));
        }
        Ok(copy)
    }

    pub fn name(entry: &Entry, runs: &[Run]) -> String {
        if runs.len() > 1 && entry.job.as_ref().is_none_or(|job| !job.contains('.')) {
            return format!("J{}/{}", entry.number, entry.name);
        }
        entry.name.clone()
    }

    /// Both the helper and the queue stage metadata with the same collision checks as outputs.
    pub fn metadata(&self, runs: &[Run], dry: bool, destinations: &mut HashSet<PathBuf>) -> Result<Vec<Copy>> {
        let mut copies = Vec::new();
        for run in runs {
            let Some(experiment) = &run.experiment else { continue };
            if !comsolq_shared::work::valid_job_id(&run.id) {
                return Err("Invalid job number in the fetch offer.".into());
            }
            let name = if runs.len() > 1 || run.id.contains('.') {
                format!("{}/experiment.json", run.id)
            } else {
                "experiment.json".to_owned()
            };
            let data = serde_json::to_vec_pretty(&serde_json::json!({
                "id": run.id, "displayId": experiment.display_id, "experiment": experiment
            }))?;
            let mut copy = self.copy(&name, dry, destinations)?;
            if let Some(output) = &mut copy.output {
                output.write_all(&data)?;
            }
            copy.compare(&format!("{:x}", Sha256::digest(data)))?;
            copies.push(copy);
        }
        copies.extend(self.table(runs, dry, destinations)?);
        Ok(copies)
    }

    /// Only the runner's own table is renewed without --replace.
    fn table(&self, runs: &[Run], dry: bool, destinations: &mut HashSet<PathBuf>) -> Result<Option<Copy>> {
        if runs.len() == 1 && !runs[0].id.contains('.') {
            return Ok(None);
        }
        let mut copy = self.copy("runs.csv", dry, destinations)?;
        let mut table = csv::Writer::from_writer(Vec::new());
        const HEADER: [&str; 5] = ["number", "script", "state", "seconds", "parameters"];
        table.write_record(HEADER)?;
        if let Some(file) = copy.current.as_mut() {
            let mut csv = csv::Reader::from_reader(file.take(64 * 1024 * 1024 + 1));
            if copy.old.is_some_and(|s| s.bytes > 64 * 1024 * 1024) || csv.headers()?.iter().ne(HEADER) {
                return Err(format!("{} is not a runner table.", copy.path.display()).into());
            }
            let ids: HashSet<_> = runs.iter().map(|run| run.id.as_str()).collect();
            let mut seen = HashSet::new();
            for record in csv.records() {
                let row = record?;
                if !row[0].starts_with('J') || !seen.insert(row[0].to_owned()) {
                    return Err("Check the job numbers in runs.csv.".into());
                }
                if !ids.contains(&row[0]) {
                    table.write_record(&row)?;
                }
            }
            use std::io::Seek;
            file.rewind()?;
        }
        for run in runs {
            let seconds = run.seconds.map(|n| n.to_string()).unwrap_or_default();
            table.write_record([&run.id, &run.script, &run.state, &seconds, &run.params])?;
        }
        let data = table.into_inner().map_err(|e| e.into_error())?;
        if let Some(file) = &mut copy.output {
            file.write_all(&data)?;
        }
        copy.replace = true;
        copy.compare(&format!("{:x}", Sha256::digest(data)))?;
        Ok(Some(copy))
    }
}

pub(super) struct Copy {
    path: PathBuf,
    old: Option<Stamp>,
    current: Option<File>,
    replace: bool,
    pub output: Option<File>,
    ready: Option<(PathBuf, Stamp)>,
}

impl Copy {
    pub fn compare(&mut self, hash: &str) -> Result<()> {
        if let Some(existing) = self.current.take() {
            if paths::digest(existing, std::io::sink())? == hash {
                self.discard();
                return Ok(());
            }
            if !self.replace {
                return Err(
                    format!("{} has different contents. Use --replace to overwrite it.", self.path.display()).into()
                );
            }
        }
        if let Some(out) = self.output.take() {
            out.sync_all()?;
            drop(out);
            let (temp, stamp) = self.ready.as_mut().ok_or("Missing staging path.")?;
            let (_, written) = paths::open(temp)?.ok_or("The staged copy disappeared.")?;
            if !stamp.same_file(written) {
                return Err("The staged copy was replaced.".into());
            }
            *stamp = written;
        }
        Ok(())
    }

    fn discard(&mut self) {
        self.output = None;
        // A folder may have been moved or replaced by a link during the copy.
        if let Some((temp, stamp)) = self.ready.take()
            && let Ok(Some((_, found))) = paths::open(&temp)
            && stamp.same_file(found)
        {
            let _ = std::fs::remove_file(temp);
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.discard();
    }
}

pub(super) fn publish(tx: &Transaction, files: &[Entry], copies: &[Copy], changes: &mut Restored) -> Result<()> {
    install(copies, changes)?;
    let at = now();
    let mut update =
        tx.prepare_cached("UPDATE file SET fetched_at=? WHERE submission_id=? AND category=? AND path=?")?;
    for file in files {
        update.execute(params![at, file.number, file.kind.id(), file.name])?;
    }
    Ok(())
}

pub(super) fn install(copies: &[Copy], changes: &mut Restored) -> Result<()> {
    for copy in copies {
        paths::check(&copy.path, copy.old)?;
        if let Some((temp, stamp)) = &copy.ready {
            if let Some(old) = copy.old {
                changes.backup(&copy.path, old)?;
            }
            changes.move_file(temp, &copy.path, *stamp)?;
        }
    }
    Ok(())
}
