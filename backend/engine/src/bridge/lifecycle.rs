//! The owner's intent survives restarts and remains separate from resource limits.

use crate::shared::{Result, history};
use comsolq_shared::settings::{HelperState, Machine};
use comsolq_shared::{Answer, OWNER};
use rusqlite::{Connection, OptionalExtension, params};

pub fn state(db: &Connection, id: &str) -> Result<Option<HelperState>> {
    let text: Option<String> =
        db.query_row("SELECT value FROM setting WHERE name='lifecycle:'||?", [id], |row| row.get(0)).optional()?;
    Ok(text.map(|s| serde_json::from_str(&s)).transpose()?)
}

pub(super) fn save(db: &Connection, id: &str, state: Option<HelperState>) -> Result<()> {
    if let Some(value) = state {
        db.execute(
            "INSERT OR REPLACE INTO setting(name,value) VALUES ('lifecycle:'||?,?)",
            params![id, serde_json::to_string(&value)?],
        )?;
    } else {
        db.execute("DELETE FROM setting WHERE name='lifecycle:'||?", [id])?;
    }
    Ok(())
}

/// An interrupted command might already have taken effect. Never repeat it on startup.
pub fn recover(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE setting SET value=? WHERE name LIKE 'lifecycle:%' AND value IN (?,?)",
        params![
            serde_json::to_string(&HelperState::Failed)?,
            serde_json::to_string(&HelperState::Closing)?,
            serde_json::to_string(&HelperState::Connecting)?
        ],
    )?;
    Ok(())
}

/// Removing a registration also forgets the old stop instruction. A later add is explicit.
pub fn reset(db: &Connection, id: &str) -> Result<()> {
    save(db, id, None)
}

pub fn check_edit(db: &Connection, id: &str) -> Result<()> {
    if matches!(state(db, id)?, Some(HelperState::Closing | HelperState::Connecting | HelperState::Draining)) {
        return Err("Wait for the helper or cancel its stop before changing the registration.".into());
    }
    Ok(())
}

pub(super) fn request(db: &mut Connection, by: history::By, machine: &Machine, connect: bool) -> Result<Answer> {
    use HelperState::*;
    if by.who != OWNER {
        return Ok(Answer::refused("Only the owner on the queue computer can control a helper."));
    }
    let tx = db.transaction()?;
    let name = &machine.name;
    let (next, message) = match (machine.helper, connect) {
        (Some(Closing | Connecting), _) => return Ok(Answer::refused("Wait for the helper to answer.")),
        (Some(Draining), true) => (None, format!("Cancelled the stop on {name}.")),
        (_, true) if !machine.online => (Some(Connecting), format!("Reconnecting the helper on {name}.")),
        (_, true) => return Ok(Answer::refused("The helper is already connected.")),
        (Some(Draining), false) => return Ok(Answer::refused("The helper is already waiting to stop.")),
        (_, false) if !machine.online => return Ok(Answer::refused("Reconnect the helper before stopping it.")),
        (_, false) => (Some(Draining), format!("{name} will stop its helper after jobs and transfers finish.")),
    };
    save(&tx, &machine.id, next)?;
    history::record(&tx, by, "helper", &message, None)?;
    tx.commit()?;
    Ok(Answer::done(message, None))
}

/// A remote attempt stays in run_control until the helper confirms receipt and cleanup.
pub(super) fn busy(db: &Connection, id: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM attempt a WHERE a.machine_id=? AND
         (a.ended_at IS NULL OR EXISTS(SELECT 1 FROM run_control c WHERE c.attempt_id=a.id)))",
        [id],
        |row| row.get(0),
    )?)
}
