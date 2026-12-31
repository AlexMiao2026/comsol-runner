//! The event is the trash manifest. Only move the recorded files and never sweep a directory.

mod recovery;
pub use recovery::recover;

use super::paths::{self, Restored, Stamp};
use super::work::Entry;
use crate::shared::{Result, history, now};
use rusqlite::{Connection, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

pub const KIND: &str = "cleaned";
const WINDOW: i64 = 10 * 60 * 1000;

#[derive(Deserialize)]
struct Deletion {
    event: i64,
    at: i64,
    files: Vec<Entry>,
    stamps: Vec<Stamp>,
    #[serde(default)]
    hashes: Vec<String>,
}

fn trash(file: &Entry, event: i64, index: usize) -> PathBuf {
    file.folder.join(".trash").join(format!("{event}-{index}"))
}

pub(super) fn delete(
    tx: &Transaction,
    by: history::By,
    event: i64,
    files: &[Entry],
    stamps: &[Stamp],
    hashes: &[String],
    changes: &mut Restored,
) -> Result<()> {
    let at = now();
    let mut before = json!({"event":event,"at":at,"files":files,"stamps":stamps,"hashes":hashes});
    for (i, file) in files.iter().enumerate() {
        paths::check(&trash(file, event, i), None)?;
    }
    recovery::save(tx, false, &mut before, files, changes)?;
    tx.execute("UPDATE event SET before=?,time=? WHERE id=?", params![before.to_string(), at, event])?;
    let mut mark = tx.prepare_cached(
        "UPDATE file SET state='deleted',deleted_at=?,deleted_by=? WHERE submission_id=? AND category=? AND path=?",
    )?;
    for (i, (file, stamp)) in files.iter().zip(stamps).enumerate() {
        mark.execute(params![at, by.who, file.number, file.kind.id(), file.name])?;
        changes.move_file(&file.path()?, &trash(file, event, i), *stamp)?;
    }
    Ok(())
}

impl Deletion {
    /// Recheck the manifest against the database and the file identity before trusting its path.
    fn verify_rows(&self, db: &Connection, deleted: bool) -> Result<()> {
        if self.event <= 0 || self.files.len() != self.stamps.len() || self.files.is_empty() {
            return Err("Incomplete trash record.".into());
        }
        let mut query = db.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM file f JOIN submission s ON f.submission_id=s.id
             JOIN submission_source x ON x.submission_id=s.id
             WHERE s.id=? AND s.folder=? AND f.category=? AND f.path=? AND f.job_id IS ? AND f.bytes=?
             AND f.sha256 IS ? AND f.deleted_at IS ? AND f.state=? AND (f.fetched_at IS NOT NULL)=?
             AND (f.deleted_at IS NULL OR f.deleted_by=(SELECT who FROM event WHERE id=?)))",
        )?;
        for file in &self.files {
            let original = file.path()?;
            let matches: bool = query.query_row(
                params![
                    file.number,
                    file.folder.to_str(),
                    file.kind.id(),
                    file.name,
                    file.job,
                    i64::try_from(file.bytes)?,
                    file.sha256,
                    deleted.then_some(self.at),
                    if deleted { "deleted" } else { &file.state },
                    file.fetched,
                    self.event
                ],
                |r| r.get(0),
            )?;
            if !matches || !matches!(file.state.as_str(), "ready" | "bad") {
                return Err(format!("The record for {} has changed.", original.display()).into());
            }
        }
        Ok(())
    }

    fn verify(&self, db: &Connection, restore: bool) -> Result<()> {
        self.verify_rows(db, true)?;
        for (i, (file, stamp)) in self.files.iter().zip(&self.stamps).enumerate() {
            let original = file.path()?;
            let saved = trash(file, self.event, i);
            if restore {
                paths::check(&original, None)?;
                paths::check(&saved, Some(*stamp))?;
            } else if let Some((_, found)) = paths::open(&saved)?
                && found != *stamp
            {
                return Err(format!("{} has changed. It was kept.", saved.display()).into());
            }
        }
        Ok(())
    }
}

pub fn undo(tx: &Transaction, before: &Value, restored: &mut Restored, dry_run: bool) -> Result<String> {
    let removed: Deletion = serde_json::from_value(before.clone())?;
    if now().saturating_sub(removed.at) >= WINDOW {
        return Err("The ten minutes to undo this cleaning have passed.".into());
    }
    if !dry_run {
        recover(tx)?;
    }
    removed.verify(tx, true)?;
    if dry_run {
        return Ok(format!("Would restore {} files.", removed.files.len()));
    }
    let mut manifest = before.clone();
    recovery::save(tx, true, &mut manifest, &removed.files, restored)?;
    if tx.execute(
        "UPDATE event SET before=? WHERE id=? AND kind=? AND undone_at IS NULL AND before=?",
        params![manifest.to_string(), removed.event, KIND, before.to_string()],
    )? != 1
    {
        return Err("The cleaning record has changed.".into());
    }
    let mut update = tx.prepare_cached(
        "UPDATE file SET state=?,deleted_at=NULL,deleted_by=NULL WHERE submission_id=? AND category=? AND path=?",
    )?;
    for (i, (file, stamp)) in removed.files.iter().zip(&removed.stamps).enumerate() {
        update.execute(params![file.state, file.number, file.kind.id(), file.name])?;
        restored.move_file(&trash(file, removed.event, i), &file.path()?, *stamp)?;
    }
    Ok(format!("Restored {} files.", removed.files.len()))
}

fn discard(db: &Connection, number: i64, before: &str, cutoff: i64) -> Result<()> {
    let removed: Deletion = serde_json::from_str(before)?;
    if removed.event != number || removed.at > cutoff {
        return Err("The trash record does not match this cleaning.".into());
    }
    removed.verify(db, false)?;
    for (i, (file, stamp)) in removed.files.iter().zip(&removed.stamps).enumerate() {
        let saved = trash(file, number, i);
        // Missing files are harmless when retrying after an interrupted expiry.
        if paths::open(&saved)?.is_some() {
            paths::check(&saved, Some(*stamp))?;
            fs::remove_file(saved)?;
        }
    }
    db.execute("UPDATE event SET before=NULL WHERE id=?", [number])?;
    Ok(())
}

pub fn expire(db: &mut Connection) -> Result<()> {
    recover(db)?;
    let cutoff = now().saturating_sub(WINDOW);
    let mut query = db.prepare_cached(
        "SELECT id,before FROM event WHERE kind=? AND time<=? AND before IS NOT NULL AND undone_at IS NULL ORDER BY id",
    )?;
    let rows = query.query_map(params![KIND, cutoff], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
    let mut error = None;
    for row in rows {
        let (number, before) = row?;
        if let Err(why) = discard(db, number, &before, cutoff) {
            error.get_or_insert(why);
        }
    }
    error.map_or(Ok(()), Err)
}
