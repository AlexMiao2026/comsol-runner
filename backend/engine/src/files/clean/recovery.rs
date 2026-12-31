//! One queue writer can have one unfinished move. The sidecar survives a rolled-back SQLite transaction.
//! Its operation ID in the cleaning event distinguishes a commit from a reused event number.

use super::{Deletion, Entry, KIND, Restored, Stamp, paths, trash};
use crate::shared::Result;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Intent {
    queue: PathBuf,
    restore: bool,
    roots: BTreeMap<i64, String>,
    previous: Option<Value>,
    manifest: Value,
}

fn queue(db: &Connection) -> Result<Option<PathBuf>> {
    // In-memory queues have no files to reopen after a restart.
    let Some(path) = db.path().filter(|path| !path.is_empty()) else { return Ok(None) };
    Ok(Some(Path::new(path).canonicalize()?))
}

// Windows canonical paths can carry a verbatim prefix even when the stored job folder does not.
fn local(path: &Path) -> &Path {
    #[cfg(windows)]
    if let Some(drive) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        return Path::new(drive);
    }
    path
}

fn owners(db: &Connection, queue: &Path, files: &[Entry]) -> Result<BTreeMap<i64, String>> {
    let mut roots = BTreeMap::new();
    let mut query = db.prepare_cached("SELECT root FROM submission_source WHERE submission_id=?")?;
    for file in files {
        if std::env::var_os("COMSOLQ_HOME").is_some() && !local(&file.folder).starts_with(local(paths::parent(queue)?))
        {
            return Err("A cleaning in a private queue must stay inside its home.".into());
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = roots.entry(file.number) {
            slot.insert(query.query_row([file.number], |row| row.get(0))?);
        }
    }
    Ok(roots)
}

pub(super) fn save(
    db: &Connection,
    restore: bool,
    manifest: &mut Value,
    files: &[Entry],
    changes: &mut Restored,
) -> Result<()> {
    let Some(queue) = queue(db)? else { return Ok(()) };
    let previous = restore.then(|| manifest.clone());
    let id: String = db.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
    manifest["operation"] = id.into();
    if restore && manifest.get("hashes").is_none() {
        // Cleanings made before the move journal had no digest for logs.
        let event = manifest["event"].as_i64().ok_or("Missing cleaning number.")?;
        let mut hashes = Vec::new();
        for (i, file) in files.iter().enumerate() {
            let (input, _) = paths::open(&trash(file, event, i))?.ok_or("Missing cleaned file.")?;
            hashes.push(paths::digest(input, std::io::sink())?);
        }
        manifest["hashes"] = hashes.into();
    }
    let roots = owners(db, &queue, files)?;
    let path = queue.with_file_name("file-move.json");
    let folder = paths::parent(&path)?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    let intent = Intent { queue, restore, roots, previous, manifest: manifest.clone() };
    serde_json::to_writer(&mut temp, &intent)?;
    temp.as_file().sync_all()?;
    let file = temp.persist_noclobber(&path)?;
    #[cfg(unix)]
    fs::File::open(folder)?.sync_all()?;
    changes.journal = Some((path, Stamp::read(&file)?));
    Ok(())
}

pub fn recover(db: &Connection) -> Result<()> {
    let Some(queue) = queue(db)? else { return Ok(()) };
    let path = queue.with_file_name("file-move.json");
    let check = || -> Result<()> {
        let Some((file, stamp)) = paths::open(&path)? else { return Ok(()) };
        let intent: Intent = serde_json::from_reader(std::io::BufReader::new(file))?;
        if intent.queue != queue {
            return Err("This record belongs to another queue.".into());
        }
        intent.reconcile(db)?;
        paths::check(&path, Some(stamp))?;
        fs::remove_file(&path)?;
        Ok(())
    };
    check().map_err(|error| {
        format!("Cannot finish the file move in {}. {error} Cleaning is paused.", path.display()).into()
    })
}

impl Intent {
    fn committed(&self, db: &Connection, removed: &Deletion) -> Result<bool> {
        let event = db
            .query_row("SELECT kind,time,before,undone_at IS NOT NULL FROM event WHERE id=?", [removed.event], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            })
            .optional()?;
        match event {
            None if !self.restore => return Ok(false),
            // A pending conflict pauses file moves only. Other events can reuse a rolled-back number.
            Some((kind, _, _, _)) if !self.restore && kind != KIND => return Ok(false),
            Some((kind, time, Some(before), undone)) if kind == KIND && time == removed.at => {
                let before: Value = serde_json::from_str(&before)?;
                if undone == self.restore && before == self.manifest {
                    return Ok(true);
                }
                if !undone && self.restore && self.previous.as_ref() == Some(&before) {
                    return Ok(false);
                }
            }
            _ => {}
        }
        Err(format!("Cleaning {} no longer matches the move record.", removed.event).into())
    }

    fn reconcile(self, db: &Connection) -> Result<()> {
        let removed: Deletion = serde_json::from_value(self.manifest.clone())?;
        if self.manifest["operation"].as_str().is_none_or(|id| id.len() != 32)
            || removed.files.len() != removed.hashes.len()
            || self.roots != owners(db, &self.queue, &removed.files)?
        {
            return Err("The move record or project has changed.".into());
        }
        let deleted = self.committed(db, &removed)? != self.restore;
        removed.verify_rows(db, deleted)?;
        // Validate the entire selection before changing even one name.
        let mut moves = Vec::new();
        for (i, (file, stamp)) in removed.files.iter().zip(&removed.stamps).enumerate() {
            let original = file.path()?;
            let saved = trash(file, removed.event, i);
            let (keep, other) = if deleted { (saved, original) } else { (original, saved) };
            let kept = present(&keep)?;
            let both = kept && present(&other)?;
            if deleted
                && (!kept || both)
                && db
                    .prepare_cached("SELECT 1 FROM job WHERE submission_id=? AND ended_at IS NULL")?
                    .exists([file.number])?
            {
                return Err(format!("J{} now has unfinished work. Its files were kept.", file.number).into());
            }
            let input = if both {
                paths::pair(&keep, &other, *stamp)?
            } else {
                let name = if kept { &keep } else { &other };
                let Some((input, found)) = paths::open(name)? else {
                    return Err(format!("Both names are missing for {}.", keep.display()).into());
                };
                if found != *stamp {
                    return Err(format!("{} has been replaced.", name.display()).into());
                }
                input
            };
            if file.sha256.as_ref().is_some_and(|hash| *hash != removed.hashes[i])
                || paths::digest(input, std::io::sink())? != removed.hashes[i]
            {
                return Err(format!("The contents of {} have changed.", file.name).into());
            }
            moves.push((keep, other, *stamp, kept, both));
        }
        for (keep, other, stamp, kept, both) in &moves {
            if *both {
                paths::pair(keep, other, *stamp)?;
                fs::remove_file(other)?;
            } else if !*kept {
                paths::transfer(other, keep, *stamp)?;
            }
        }
        for (keep, other, stamp, _, _) in moves {
            paths::check(&keep, Some(stamp))?;
            paths::check(&other, None)?;
        }
        Ok(())
    }
}

fn present(path: &Path) -> Result<bool> {
    let folder = paths::parent(path)?;
    Ok(paths::directory(folder)? == folder && paths::metadata(path)?.is_some())
}
