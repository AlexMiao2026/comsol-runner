pub mod progress;
mod read;
pub mod timeline;
pub mod watch;

pub use read::read;

use crate::shared::Result;
use crate::shared::history::{self, By};
use comsolq_shared::Answer;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde_json::{Value, json};

pub(crate) const BUILDING: &str = "Building the model";
pub(crate) const COLLECTING: &str = "Collecting the files";

pub const KIND: &str = "queue";
/// Who paused the whole queue. While it goes on there is no such setting.
const PAUSED_BY: &str = "queue_paused_by";

pub fn pause(db: &mut Connection, by: By, paused: bool) -> Result<Answer> {
    let tx = db.transaction()?;
    let before = paused_by(&tx)?;
    if before.is_some() == paused {
        return Ok(Answer::done(
            if paused { "The queue is paused already." } else { "The queue goes on already." },
            None,
        ));
    }
    set_paused(&tx, paused.then_some(by.who))?;
    let text = if paused { "The queue is paused. Running jobs go on." } else { "The queue goes on." };
    let number = history::record(&tx, by, KIND, text, Some(&json!({ PAUSED_BY: before })))?;
    tx.commit()?;
    Ok(Answer::done(text, Some(number)))
}

pub fn undo(tx: &Transaction, before: &Value) -> Result<String> {
    let who = before[PAUSED_BY].as_str();
    set_paused(tx, who)?;
    Ok(if who.is_some() { "The queue is paused again." } else { "The queue goes on again." }.into())
}

pub fn paused_by(db: &Connection) -> Result<Option<String>> {
    Ok(db.query_row("SELECT value FROM setting WHERE name = ?", [PAUSED_BY], |row| row.get(0)).optional()?)
}

fn set_paused(tx: &Transaction, who: Option<&str>) -> Result<()> {
    match who {
        Some(who) => tx.execute("INSERT OR REPLACE INTO setting (name, value) VALUES (?, ?)", [PAUSED_BY, who])?,
        None => tx.execute("DELETE FROM setting WHERE name = ?", [PAUSED_BY])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::database;

    #[test]
    fn a_pause_is_written_down_and_can_be_taken_back_once() {
        let mut db = database::for_test();
        let by = By { who: "Codex", command: Some("comsolq pause") };
        let Answer::Done { undo: Some(number), .. } = pause(&mut db, by, true).unwrap() else { panic!("not done") };
        assert_eq!(paused_by(&db).unwrap().as_deref(), Some("Codex"));
        assert!(matches!(pause(&mut db, by, true).unwrap(), Answer::Done { undo: None, .. }), "it was paused already");

        let back = |db: &mut Connection| {
            history::undo(db, by, number, &comsolq_shared::work::Context::owner(), |tx, kind, before| {
                assert_eq!(kind, KIND);
                undo(tx, before)
            })
            .unwrap()
        };
        assert_eq!(back(&mut db), Answer::done("The queue goes on again.", None));
        assert_eq!(paused_by(&db).unwrap(), None);
        assert_eq!(back(&mut db), Answer::refused("This was taken back already."));
        let texts: Vec<String> = db
            .prepare("SELECT text FROM event ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|t| t.unwrap())
            .collect();
        assert_eq!(texts, ["The queue is paused. Running jobs go on.", "The queue goes on again."]);
    }
}
