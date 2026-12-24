//! One recording preference for all registered computers.

use super::KIND;
use crate::shared::{Result, history};
use comsolq_shared::{Answer, settings::Recording};
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::json;

pub fn read(db: &Connection) -> Result<Recording> {
    let saved: Option<String> =
        db.query_row("SELECT value FROM setting WHERE name='recording'", [], |r| r.get(0)).optional()?;
    let recording: Recording = saved.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default();
    Ok(recording.validate()?)
}

pub fn change(db: &mut Connection, by: history::By, recording: Recording) -> Result<Answer> {
    if let Err(message) = recording.validate() {
        return Ok(Answer::refused(message));
    }
    let tx = db.transaction()?;
    let old = read(&tx)?;
    if old == recording {
        return Ok(Answer::done("Nothing changed.", None));
    }
    let text = restore(&tx, recording)?;
    let number = history::record(&tx, by, KIND, &text, Some(&json!({ "recording": old })))?;
    tx.commit()?;
    Ok(Answer::done(text, Some(number)))
}

pub(super) fn restore(tx: &Transaction, recording: Recording) -> Result<String> {
    tx.execute(
        "INSERT OR REPLACE INTO setting(name,value) VALUES ('recording',?)",
        [serde_json::to_string(&recording.validate()?)?],
    )?;
    let seconds = recording.interval;
    Ok(if recording.enabled {
        format!("Recording memory use and pressure every {seconds} seconds.")
    } else {
        format!("Recording is paused. The sample interval is {seconds} seconds.")
    })
}
