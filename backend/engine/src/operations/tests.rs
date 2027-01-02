use super::*;
use crate::shared::{example, now};
use comsolq_shared::queue::{Fixed, Gpu, Priority};
use comsolq_shared::work::{Changes, Choice, Context, Place, WaitingOrder};
use rusqlite::params;
use serde_json::json;

const BY: history::By = history::By { who: "Codex", command: Some("comsolq") };

fn setup() -> Connection {
    let db = example::database();
    db.execute_batch(
        "INSERT INTO submission_source VALUES(1,'/other/snap-clip'),(2,'/work/snap-clip');
        UPDATE submission SET session='claude:test', project='snap-clip';
        INSERT INTO job_input(job_id,class,java_io,patterns) SELECT id,'Clip.class',0,'[]' FROM job;",
    )
    .unwrap();
    db
}

fn context() -> Context {
    Context { project: "/work/snap-clip".into(), session: Some("claude:test".into()), any: false, dry_run: false }
}

fn ask(db: &mut Connection, action: Action) -> Report {
    let mut delivery = Delivery::default();
    if matches!(action, Action::Wait { .. }) {
        alerts(db).unwrap();
    }
    let req = Request { context: context(), action };
    let report = act(db, BY, &req, &State::default(), &Default::default(), &mut delivery, &Default::default()).unwrap();
    if let Some(token) = report.data["receipt"].as_u64() {
        delivery.receipt(db, &req.context, token, false).unwrap();
    }
    report
}

fn waiting(db: &mut Connection, names: &[&str]) -> Report {
    ask(db, Action::Wait { jobs: names.iter().map(|id| id.to_string()).collect(), wake: false })
}

fn number(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn back(db: &mut Connection, report: &Report) -> Result<comsolq_shared::Answer> {
    history::undo(db, BY, report.undo.unwrap(), &context(), |tx, kind, value| {
        assert_eq!(kind, KIND);
        undo(tx, value)
    })
}

fn stop(id: &str) -> Action {
    Action::Stop {
        jobs: vec![id.into()],
        mine: false,
        waiting_only: false,
        keep: false,
        note: Some("Check the gap".into()),
    }
}

fn finish(db: &mut Connection, id: &str, error: Option<&str>) {
    let tx = db.transaction().unwrap();
    tx.execute("UPDATE job SET state='running',paused_by=NULL,paused_why=NULL WHERE id=? AND state='waiting'", [id])
        .unwrap();
    tx.execute("UPDATE job SET state=CASE WHEN ?1 IS NULL THEN 'done' ELSE 'failed' END,error_title=?1,ended_at=?2 WHERE id=?3",
        params![error,now(),id]).unwrap();
    ended(&tx, id).unwrap();
    tx.commit().unwrap();
}

// Keep the full Cargo test names stable for existing exact filters.
include!("tests/selection.rs");
include!("tests/moves.rs");
include!("tests/removal.rs");
include!("tests/notifications.rs");
include!("tests/replacements.rs");
include!("tests/logs.rs");
include!("tests/python.rs");
