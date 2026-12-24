//! Everything that happened, in order, and taking a change back.

use super::{Result, now};
use comsolq_shared::{Answer, work::Context};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

/// Who made a change, and what was typed for it.
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub who: &'a str,
    pub command: Option<&'a str>,
}

/// Writes down a change together with it, and returns its number. `before` holds the old values.
pub fn record(tx: &Transaction, by: By, kind: &str, text: &str, before: Option<&Value>) -> Result<i64> {
    tx.execute(
        "INSERT INTO event (time, who, kind, text, command, before) VALUES (?, ?, ?, ?, ?, ?)",
        params![now(), by.who, kind, text, by.command, before.map(Value::to_string)],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Takes one change back. `restore` puts the old values in place and says in a sentence what is true again.
pub fn undo(
    db: &mut Connection,
    by: By,
    number: i64,
    context: &Context,
    restore: impl FnOnce(&Transaction, &str, &Value) -> Result<String>,
) -> Result<Answer> {
    let tx = db.transaction()?;
    let event = tx
        .query_row("SELECT kind, before, undone_at FROM event WHERE id = ?", [number], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<i64>>(2)?))
        })
        .optional()?;
    let (kind, before) = match event {
        None => return Ok(Answer::refused(format!("There is no change {number}."))),
        Some((_, _, Some(_))) => return Ok(Answer::refused("This was taken back already.")),
        Some((_, None, None)) => return Ok(Answer::refused("This cannot be taken back.")),
        Some((kind, Some(before), None)) => (kind, before),
    };
    // Queue and computer changes have no linked jobs. Check every project before restoring any file or job.
    if !context.any
        && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM event_job e JOIN job j ON j.id=e.job_id
             LEFT JOIN submission_source x ON x.submission_id=j.submission_id
             WHERE e.event_id=? AND x.root IS NOT ?)",
            params![number, context.project],
            |row| row.get::<_, bool>(0),
        )?
    {
        return Ok(Answer::refused("This change includes another project. Use --any to take it back."));
    }
    let text = restore(&tx, &kind, &serde_json::from_str(&before)?)?;
    if context.dry_run {
        tx.rollback()?;
        return Ok(Answer::done(format!("Preview. {text} Nothing has changed."), None));
    }
    tx.execute("UPDATE event SET undone_at = ? WHERE id = ?", params![now(), number])?;
    record(&tx, by, &kind, &text, None)?;
    tx.commit()?;
    Ok(Answer::done(text, None))
}
