//! Recording is independent of machine limits, hardware refreshes and live protection.

use super::KIND;
use crate::shared::{Result, history};
use comsolq_shared::{Answer, settings::Recording};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::json;

pub fn change(db: &mut Connection, by: history::By, machine: &str, recording: Recording) -> Result<Answer> {
    if let Err(message) = recording.validate() {
        return Ok(Answer::refused(message));
    }
    let tx = db.transaction()?;
    let Some(old) = tx
        .query_row(
            "SELECT recording_enabled,recording_interval FROM machine WHERE id=? AND removed_at IS NULL",
            [machine],
            |r| Ok(Recording { enabled: r.get(0)?, interval: r.get(1)? }),
        )
        .optional()?
    else {
        return Ok(Answer::refused("That computer is no longer registered."));
    };
    if old == recording {
        return Ok(Answer::done("Nothing changed.", None));
    }
    let text = restore(&tx, machine, recording)?;
    let number = history::record(&tx, by, KIND, &text, Some(&json!({ "machine": machine, "recording": old })))?;
    tx.commit()?;
    Ok(Answer::done(text, Some(number)))
}

pub(super) fn restore(tx: &Transaction, machine: &str, recording: Recording) -> Result<String> {
    recording.validate()?;
    let name: String = tx.query_row(
        "UPDATE machine SET recording_enabled=?1,recording_interval=?2 WHERE id=?3 AND removed_at IS NULL RETURNING name",
        rusqlite::params![recording.enabled, recording.interval, machine], |r| r.get(0)
    ).optional()?.ok_or("That computer is no longer registered.")?;
    let seconds = recording.interval;
    Ok(if recording.enabled {
        format!("Recording memory use and pressure on {name} every {seconds} seconds.")
    } else {
        format!("Recording on {name} is paused. The sample interval is {seconds} seconds.")
    })
}
