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
    let report = act(db, BY, &req, &State::default(), &Default::default(), &mut delivery).unwrap();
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

#[test]
fn selection_and_history_match_exact_roots_and_run_numbers() {
    let mut db = setup();
    for id in ["J1", "J2.4", "J02", "J2.0", "invalid"] {
        assert!(select(&db, &[id.into()], &context(), true).is_err());
    }
    let ids = select(&db, &["J2.3".into(), "J2".into()], &context(), true).unwrap();
    assert_eq!(ids, ["J2.3", "J2.1", "J2.2"]);
    assert_eq!(select(&db, &["J1".into()], &Context { any: true, ..context() }, true).unwrap(), ["J1"]);
    assert_eq!(ask(&mut db, Action::Mine).data["ids"], json!(["J2"]));
    for (project, total) in [(context().project, 3), ("snap-clip".into(), 4)] {
        let history = ask(
            &mut db,
            Action::History {
                before: None,
                last_seconds: None,
                project: Some(project),
                state: Some("done".into()),
                search: Some("JAVA".into()),
            },
        );
        assert_eq!(history.data["jobs"].as_array().unwrap().len(), total);
    }
    assert!(
        ask(&mut db, Action::History { before: None, last_seconds: Some(1), project: None, state: None, search: None })
            .message
            .contains("No ended")
    );
}

#[test]
fn history_keeps_live_siblings_and_only_includes_an_old_run_by_its_number() {
    let mut db = setup();
    finish(&mut db, "J2.2", Some("No selection"));
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,latest,state,ended_at)
         VALUES ('J2.4',2,4,'Clip','Old.java','load',1,'{}','s5','f5',5,0,'stopped',99000);",
    ).unwrap();
    let mut history = |search: &str| {
        let report = ask(
            &mut db,
            Action::History {
                before: None,
                last_seconds: Some(60),
                project: None,
                state: Some("failed".into()),
                search: Some(search.into()),
            },
        );
        report.data["jobs"].as_array().unwrap().iter().map(|j| j["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(history("J2.3"), ["J2.1", "J2.2", "J2.3"]);
    assert!(history("Old.java").is_empty());
    assert_eq!(history("j2.4"), ["J2.1", "J2.2", "J2.3", "J2.4"]);
}

#[test]
fn undo_checks_every_job_in_a_mixed_change_before_restoring_any_of_them() {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
         VALUES ('J1.1',1,1,'Clip','Clip.java','load',1,'{}','s5','f5',5);",
    )
    .unwrap();
    let request = Request {
        context: Context { any: true, ..context() },
        action: Action::Pause { jobs: vec!["J2.3".into(), "J1.1".into()], paused: true },
    };
    let report = act(&mut db, BY, &request, &State::default(), &Default::default(), &mut Delivery::default()).unwrap();
    assert!(matches!(back(&mut db, &report).unwrap(), comsolq_shared::Answer::Refused { .. }));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 2);
    let answer =
        history::undo(&mut db, BY, report.undo.unwrap(), &request.context, |tx, _, before| undo(tx, before)).unwrap();
    assert!(matches!(answer, comsolq_shared::Answer::Done { .. }));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 0);
}

#[test]
fn choices_preview_and_undo() {
    let mut db = setup();
    let mut settings = Changes {
        machine: Some(Choice::Fixed("wIn".into())),
        cores: Some(Choice::Fixed(8)),
        memory: Some(Choice::Fixed(16)),
        gpu: Some(Choice::Fixed(Gpu::On)),
        priority: Some(Priority::High),
        ..Changes::default()
    };
    let action = Action::Set { jobs: vec!["J2".into()], change: settings.clone() };
    let preview = act(
        &mut db,
        BY,
        &Request { context: Context { dry_run: true, ..context() }, action: action.clone() },
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
    )
    .unwrap();
    assert!(preview.undo.is_none());
    assert_eq!(preview.data["plan"][0]["set"]["cores"], 8);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    let changed = ask(&mut db, action);
    assert_eq!(changed.data["jobs"], json!(["J2.3"]));
    assert_eq!(number(&db, "SELECT count(*) FROM event_job"), 1);
    assert_eq!(number(&db, "SELECT asked_memory_mb FROM job WHERE id='J2.3'"), 16384);
    back(&mut db, &changed).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    assert!(choices(&db, &settings, &Fixed::default(), false).is_err());
    settings.cores = Some(Choice::Fixed(25));
    assert!(choices(&db, &settings, &Fixed::default(), true).is_err());
    settings.cores = Some(Choice::Auto);
    settings.memory = Some(Choice::Fixed(53));
    assert!(choices(&db, &settings, &Fixed::default(), true).is_err());
}

#[test]
fn cutoff_requires_an_explicit_edit_and_survives_moves() -> Result<()> {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=0 WHERE id='J2.2'")?;
    let first =
        Action::Move { jobs: vec!["J2.3".into()], place: Place::First, priority: None, expected: None, machine: None };
    let req = Request { context: context(), action: first.clone() };
    let error = edit::change(&mut db, BY, &req, &State::default(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("Choose Cutoff explicitly"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    let change = Changes { priority: Some(Priority::Cutoff), ..Changes::default() };
    let edit = ask(&mut db, Action::Set { jobs: vec!["J2.3".into()], change });
    let moved = ask(&mut db, first);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 0);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.3'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 4);
    back(&mut db, &moved)?;
    back(&mut db, &edit)?;
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    Ok(())
}

#[test]
fn explicit_moves_preview_both_sides_of_a_priority_boundary_and_undo() -> Result<()> {
    let mut db = setup();
    db.execute_batch(
        "UPDATE job SET state='waiting', priority=0 WHERE id='J2.2';
         INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,priority)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5,3);",
    )?;
    let state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let movement = |place, priority| Action::Move {
        jobs: vec!["J2.4".into()],
        place,
        priority: Some(priority),
        expected: Some(WaitingOrder::of(&state)),
        machine: None,
    };
    let mut req = Request {
        context: Context { dry_run: true, ..context() },
        action: movement(Place::After("J2.2".into()), Priority::Cutoff),
    };
    let preview = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert!(preview.message.contains("interrupt"));
    assert_eq!(preview.data["priority"], "cutoff");
    assert_eq!(preview.data["place"], 2);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 3);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    req.context.dry_run = false;
    let report = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 0);
    back(&mut db, &report)?;
    req.action = movement(Place::Before("J2.3".into()), Priority::Medium);
    let report = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(report.data["place"], 2);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 2);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.4'"), 4);
    back(&mut db, &report)?;
    req.action = movement(Place::Before("J2.3".into()), Priority::Low);
    let error = edit::change(&mut db, BY, &req, &state, &Default::default()).unwrap_err();
    assert!(error.to_string().contains("different priority"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.4'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.4'"), 5);
    Ok(())
}

#[test]
fn a_changed_target_between_preview_and_drop_blocks_the_move() -> Result<()> {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=0 WHERE id='J2.2'")?;
    let state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let mut req = Request {
        context: Context { dry_run: true, ..context() },
        action: Action::Move {
            jobs: vec!["J2.3".into()],
            place: Place::Before("J2.2".into()),
            priority: Some(Priority::Cutoff),
            expected: Some(WaitingOrder::of(&state)),
            machine: None,
        },
    };
    let preview = edit::change(&mut db, BY, &req, &state, &Default::default())?;
    assert_eq!(preview.data["place"], 1);
    db.execute_batch("UPDATE job SET priority=1 WHERE id='J2.2'")?;
    let current = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    req.context.dry_run = false;
    let error = edit::change(&mut db, BY, &req, &current, &Default::default()).unwrap_err();
    assert!(error.to_string().contains("queue changed"));
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 2);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    Ok(())
}

#[test]
fn moves_preserve_queue_order_and_are_guarded_after_start() {
    let mut db = setup();
    db.execute_batch("UPDATE job SET state='waiting',priority=1 WHERE id='J2.2'").unwrap();
    let action = Action::Move {
        jobs: vec!["J2.3".into()],
        place: Place::Before("J2.2".into()),
        priority: None,
        expected: None,
        machine: None,
    };
    let report = ask(&mut db, action);
    assert_eq!(number(&db, "SELECT priority FROM job WHERE id='J2.3'"), 1);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.3'"), 3);
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 4);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT place FROM job WHERE id='J2.2'"), 3);
    let paused = ask(&mut db, Action::Pause { jobs: vec!["J2".into()], paused: true });
    db.execute_batch("UPDATE job SET state='running',paused_by=NULL WHERE id='J2.3'").unwrap();
    assert!(back(&mut db, &paused).is_err());
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 1);
}

#[test]
fn moves_keep_the_order_of_runs_that_can_return_after_cutoff() -> Result<()> {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,priority)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5,2),
                ('J2.5',2,5,'Clip','Clip.java','load',1,'{}','s6','f6',9,1);",
    )?;
    let positions = |db: &Connection| {
        db.prepare("SELECT place FROM job WHERE ended_at IS NULL ORDER BY run")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let action = Action::Move {
        jobs: vec!["J2.4".into()],
        place: Place::Before("J2.3".into()),
        priority: None,
        expected: None,
        machine: None,
    };
    let report = ask(&mut db, action.clone());
    assert_eq!(positions(&db), [3, 5, 4, 9]);
    back(&mut db, &report)?;
    assert_eq!(positions(&db), [3, 4, 5, 9]);

    // A smaller job could have started while an older one waited for room.
    db.execute_batch("UPDATE job SET place=2 WHERE id='J2.3'; UPDATE job SET state='stopping' WHERE id='J2.2'")?;
    let report = ask(&mut db, action);
    assert_eq!(positions(&db), [5, 3, 2, 9]);
    back(&mut db, &report)?;
    assert_eq!(positions(&db), [3, 2, 5, 9]);
    Ok(())
}

#[test]
fn a_launch_between_preview_and_removal_protects_the_whole_selection() {
    let mut db = setup();
    db.execute("UPDATE job SET state='waiting' WHERE id='J2.2'", []).unwrap();
    let mut request = Request {
        context: Context { dry_run: true, ..context() },
        action: Action::Stop {
            jobs: vec!["J2.3".into(), "J2.2".into()],
            mine: false,
            waiting_only: true,
            keep: true,
            note: None,
        },
    };
    let preview = edit::change(&mut db, BY, &request, &State::default(), &Default::default()).unwrap();
    assert_eq!(preview.data["jobs"], json!(["J2.3", "J2.2"]));
    request.context.dry_run = false;
    db.execute("UPDATE job SET state='running' WHERE id='J2.2'", []).unwrap();
    let error = edit::change(&mut db, BY, &request, &State::default(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("J2.2 is no longer waiting"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='running'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM message"), 0);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    let Action::Stop { jobs, .. } = &mut request.action else { panic!() };
    jobs.pop();
    let report = ask(&mut db, request.action);
    assert_eq!(report.data["jobs"], json!(["J2.3"]));
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
}

#[test]
fn stop_signals_running_and_only_restores_waiting() {
    let mut db = setup();
    let report = ask(&mut db, stop("J2"));
    assert_eq!(number(&db, "SELECT force_stop FROM job_input WHERE job_id='J2.2'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='stopping'"), 1);
    assert_eq!(waiting(&mut db, &["J2.3"]).code, 3);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='stopping'"), 1);
}

#[test]
fn a_removal_and_its_message_are_undone_together() {
    let mut db = setup();
    finish(&mut db, "J2.2", None);
    let report = ask(&mut db, stop("J2.3"));
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended'"), 1);
    assert!(waiting(&mut db, &["J2"]).message.contains("Check the gap"));
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE withdrawn_at IS NULL"), 0);
    assert_eq!(waiting(&mut db, &["J2"]).data["pending"], true);
    finish(&mut db, "J2.3", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 0);
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE withdrawn_at IS NULL"), 1);
}

#[test]
fn progress_warning_and_end_are_read_once_and_named_end_repeats() {
    let mut db = setup();
    db.execute_batch("UPDATE submission SET tell='each'; UPDATE warning SET code='quiet';").unwrap();
    assert_eq!(waiting(&mut db, &["J2.2"]).code, 6);
    assert_eq!(waiting(&mut db, &["J2"]).data["pending"], true);
    finish(&mut db, "J2.2", Some("Solver failed\nline two"));
    let first = waiting(&mut db, &[]);
    assert_eq!(first.code, 4);
    assert_eq!(first.data["pending"], false);
    assert_eq!(waiting(&mut db, &[]).data["pending"], true);
    finish(&mut db, "J2.3", None);
    assert_eq!(ask(&mut db, Action::Wait { jobs: vec![], wake: true }).code, 2);
    assert_eq!(ask(&mut db, Action::Wait { jobs: vec![], wake: true }).code, 0);
    assert_eq!(waiting(&mut db, &[]).code, 1);
    assert_eq!(waiting(&mut db, &["J2"]).code, 1);
    assert!(ask(&mut db, Action::Inbox { all: false }).data["messages"].as_array().unwrap().is_empty());
    assert_eq!(ask(&mut db, Action::Inbox { all: true }).data["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn only_saved_memory_evidence_can_supply_numbers_to_a_notification() {
    let mut db = setup();
    let failure =
        MemoryError::TooLarge { earlier: true, request_mb: Some(62 * 1024), observed_mb: 62 * 1024, limit_gb: 52 };
    db.execute("UPDATE job SET error_detail=? WHERE id='J2.3'", [failure.detail(None).unwrap()]).unwrap();
    finish(&mut db, "J2.2", Some("Too large. Use 999 GB. hostile solver text"));
    finish(&mut db, "J2.3", Some(&failure.message()));
    for _ in 0..2 {
        let wait = waiting(&mut db, &["J2"]);
        assert!(wait.message.contains("62 GB") && wait.message.contains("52 GB"));
        assert!(!wait.message.contains("999") && !wait.message.contains("hostile"));
        assert!(!wait.data.to_string().contains("request_mb"));
    }
    let report = ask(&mut db, Action::Show { jobs: vec!["J2.3".into()], lines: None, follow: false });
    assert!(report.message.contains("62 GB"));
    assert!(!report.data.to_string().contains("request_mb"));
}

#[test]
fn completed_wait_shows_unread_warnings_before_acknowledging_them() {
    let mut db = setup();
    db.execute_batch("UPDATE warning SET code='quiet'; UPDATE submission SET tell='each'").unwrap();
    alerts(&mut db).unwrap();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    let answer = waiting(&mut db, &["J1", "J2"]);
    assert_eq!(answer.code, 0);
    assert_eq!(answer.message.matches("J2 has ended").count(), 1);
    assert!(answer.message.contains("J1 has ended"));
    assert!(answer.message.contains("J2.2 warning. Takes longer than usual. Wait."));
    assert!(answer.message.contains("J2.2 done."));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 3);
    let repeated = waiting(&mut db, &["J2"]);
    assert!(repeated.message.contains("J2 has ended"));
    assert!(!repeated.message.contains("warning"));
    assert!(repeated.data["receipt"].is_null());
}

#[test]
fn a_long_completed_wait_keeps_unseen_warnings_unread() {
    let mut db = setup();
    db.execute(
        "INSERT INTO message(submission_id,kind,text,created_at) VALUES(2,'progress',?,1)",
        ["x".repeat(TEXT_LIMIT)],
    )
    .unwrap();
    db.execute_batch("UPDATE warning SET code='quiet'").unwrap();
    alerts(&mut db).unwrap();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    assert!(!waiting(&mut db, &["J2"]).message.contains("Takes longer"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message WHERE kind='warning'"), 0);
    assert!(waiting(&mut db, &["J2"]).message.contains("Takes longer"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 3);
}

#[test]
fn a_hook_waits_for_news_without_stealing_an_open_wait() {
    let mut db = setup();
    let mut delivery = Delivery::default();
    let hook = Request { context: context(), action: Action::Wait { jobs: vec![], wake: true } };
    let wait = Request { context: context(), action: Action::Wait { jobs: vec!["J2".into()], wake: false } };
    let prefix = Request { context: context(), action: Action::Prefix };
    let mut call = |db: &mut Connection, request: &Request| {
        act(db, BY, request, &State::default(), &Default::default(), &mut delivery).unwrap()
    };
    assert_eq!(call(&mut db, &hook).data["pending"], true);
    assert_eq!(call(&mut db, &wait).data["pending"], true);
    assert_eq!(call(&mut db, &hook).code, 0);
    finish(&mut db, "J2.2", Some("hostile solver text\nsecond line"));
    finish(&mut db, "J2.3", None);
    assert_eq!(call(&mut db, &prefix).data["messages"], json!([]));
    assert_eq!(call(&mut db, &hook).code, 0);
    let end = call(&mut db, &wait);
    assert_eq!(end.code, 1);
    assert_eq!(end.data["messages"][0]["submission"], "J2");
    assert!(!serde_json::to_string(&end).unwrap().contains("hostile"));
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 0);
    assert_eq!(call(&mut db, &prefix).data["messages"], json!([]));
    let receipt = Action::Receipt { token: end.data["receipt"].as_u64().unwrap(), json: false };
    let mut confirm =
        Request { context: Context { session: Some("claude:other".into()), ..context() }, action: receipt };
    call(&mut db, &confirm);
    assert_eq!(number(&db, "SELECT count(read_at) FROM message"), 0);
    confirm.context = context();
    call(&mut db, &confirm);
    assert_eq!(number(&db, "SELECT count(read_at) FROM message WHERE way='wait'"), 1);
}

#[test]
fn a_shortened_answer_leaves_unprinted_mail_for_the_next_command() {
    for json in [false, true] {
        let mut db = setup();
        for text in ["J2 ".to_owned() + &"x".repeat(TEXT_LIMIT), "J2 next".into()] {
            db.execute("INSERT INTO message (submission_id,kind,text,created_at) VALUES (2,'progress',?,1)", [text])
                .unwrap();
        }
        let mut delivery = Delivery::default();
        let req = Request { context: context(), action: Action::Prefix };
        let report = act(&mut db, BY, &req, &State::default(), &Default::default(), &mut delivery).unwrap();
        assert_eq!(report.data["messages"].as_array().unwrap().len(), 2);
        assert!(!report.message.contains("J2 next"));
        delivery.receipt(&mut db, &req.context, report.data["receipt"].as_u64().unwrap(), json).unwrap();
        assert_eq!(number(&db, "SELECT count(read_at) FROM message"), if json { 2 } else { 1 });
    }
}

#[test]
fn owner_and_terminal_mail_never_wakes_or_crosses_sessions() {
    let mut db = setup();
    finish(&mut db, "J2.2", None);
    finish(&mut db, "J2.3", None);
    for session in [None, Some("wt:one".to_owned())] {
        let mut delivery = Delivery::default();
        db.execute("UPDATE submission SET session=?", [&session]).unwrap();
        let owner = Context { session, ..context() };
        let other = Context { session: Some("wt:two".into()), ..context() };
        assert_eq!(mail::inbox(&db, &other, false, &mut delivery).unwrap().data["messages"], json!([]));
        assert_eq!(mail::wait(&db, &owner, &[], true, &State::default(), &mut delivery).unwrap().code, 0);
        let preview = Context { dry_run: true, ..owner.clone() };
        assert!(mail::inbox(&db, &preview, false, &mut delivery).unwrap().data["receipt"].is_null());
        assert_eq!(mail::inbox(&db, &owner, false, &mut delivery).unwrap().data["messages"][0]["submission"], "J2");
    }
}

#[test]
fn stop_mine_gives_one_message_for_many_removals_and_keeps_the_other_project() {
    let mut db = setup();
    db.execute_batch(
        "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
         VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5),
                ('J1.1',1,1,'Clip','Clip.java','load',1,'{}','s6','f6',6);",
    )
    .unwrap();
    finish(&mut db, "J2.2", None);
    let report = ask(&mut db, Action::Stop { jobs: vec![], mine: true, waiting_only: false, keep: true, note: None });
    assert_eq!(report.data["jobs"], json!(["J2.3", "J2.4"]));
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 1);
    back(&mut db, &report).unwrap();
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting'"), 3);
}

#[test]
fn matching_failures_hold_once_and_a_success_releases() {
    for succeeds in [false, true] {
        let mut db = setup();
        db.execute_batch(
            "INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place)
            VALUES ('J2.4',2,4,'Clip','Clip.java','load',1,'{}','s5','f5',5);",
        )
        .unwrap();
        // Start from a batch with two failing runs and a third one already running in parallel.
        db.execute_batch(
            "DELETE FROM job WHERE id='J2.1';
            INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,state)
            VALUES ('J2.1',2,1,'Clip','Clip.java','load',1,'{}','s1','f2',2,'running')",
        )
        .unwrap();
        if succeeds {
            db.execute_batch("UPDATE job SET state='running' WHERE id='J2.3'").unwrap();
        }
        finish(&mut db, "J2.1", Some("No selection"));
        finish(&mut db, "J2.2", Some("No selection"));
        assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by='engine'"), if succeeds { 1 } else { 2 });
        if succeeds {
            assert_eq!(waiting(&mut db, &["J2"]).code, 4);
            finish(&mut db, "J2.3", None);
            assert_eq!(number(&db, "SELECT count(*) FROM job WHERE paused_by IS NOT NULL"), 0);
        } else {
            assert_eq!(waiting(&mut db, &["J2"]).code, 6);
            assert_eq!(waiting(&mut db, &["J2"]).code, 6);
            ask(&mut db, Action::Pause { jobs: vec!["J2".into()], paused: false });
            finish(&mut db, "J2.3", Some("No selection"));
            assert_eq!(waiting(&mut db, &["J2"]).code, 4);
            assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='decision'"), 1);
        }
    }
}

fn with_replacement() -> Connection {
    let db = setup();
    db.execute_batch(
        "UPDATE job SET latest=0,state='stopped',ended_at=95010 WHERE id='J2.3';
        INSERT INTO submission(id,name,project,agent,session,machine_id,folder,submitted_at)
          VALUES (3,'Clip','snap-clip','Codex','claude:test','win','J3',96000);
        INSERT INTO submission_source VALUES(3,'/work/snap-clip');
        INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,again_of)
          VALUES ('J3',3,0,'Clip','Clip.java','load',1,'{}','s4','f4',5,'J2.3');",
    )
    .unwrap();
    db
}

#[test]
fn stale_stop_kill_and_remove_leave_the_replacement_and_other_runs_untouched() {
    let mut db = with_replacement();
    for label in ["J2.3", "J2"] {
        for (keep, waiting_only) in [(true, false), (false, false), (true, true)] {
            let action = Action::Stop { jobs: vec![label.into()], mine: false, waiting_only, keep, note: None };
            let request = Request { context: context(), action };
            let error = act(&mut db, BY, &request, &State::default(), &Default::default(), &mut Delivery::default())
                .unwrap_err();
            assert!(error.to_string().contains("J2.3 was replaced by J3"));
        }
    }
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE id='J3' AND state='waiting'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE id='J2.2' AND state='running'"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
}

#[test]
fn a_replacement_is_part_of_the_original_batch() {
    let mut db = with_replacement();
    assert_eq!(select(&db, &["J2".into(), "J3".into()], &context(), true).unwrap(), ["J2.1", "J2.2", "J3"]);
    for label in ["J2", "J2.3"] {
        let error = select_current(&db, &[label.into()], &context()).unwrap_err();
        assert!(error.to_string().contains("J2.3 was replaced by J3"));
    }
    assert_eq!(select_current(&db, &["J3".into()], &context()).unwrap(), ["J3"]);
    finish(&mut db, "J2.2", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 4);
    finish(&mut db, "J3", None);
    assert_eq!(waiting(&mut db, &["J2"]).code, 0);
    assert_eq!(number(&db, "SELECT count(*) FROM message WHERE kind='ended' AND submission_id=2"), 1);
}

#[test]
fn pending_helper_receipt_does_not_hide_the_final_log() -> Result<()> {
    let mut db = setup();
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let scratch = root.join("attempt-1");
    let logs = root.join("logs").join("J2.2");
    std::fs::create_dir(&scratch)?;
    std::fs::create_dir_all(&logs)?;
    std::fs::write(scratch.join("script.log"), "running\n")?;
    std::fs::write(logs.join("script.log"), "ALL DONE\n")?;
    db.execute("UPDATE submission SET folder=? WHERE id=2", [root.to_str()])?;
    db.execute("INSERT INTO run_control(attempt_id,group_name,folder) VALUES(3,'worker',?)", [scratch.to_str()])?;
    let show = Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false };
    assert_eq!(ask(&mut db, show.clone()).data["jobs"][0]["log"], json!(["script.log", "running"]));
    db.execute("UPDATE attempt SET ended_at=? WHERE id=3", [now()])?;
    finish(&mut db, "J2.2", None);
    assert_eq!(number(&db, "SELECT count(*) FROM run_control WHERE attempt_id=3"), 1);
    assert_eq!(ask(&mut db, show).data["jobs"][0]["log"], json!(["script.log", "ALL DONE"]));
    Ok(())
}

#[test]
fn show_tails_the_real_log_files_and_follow_reports_tens() {
    let mut db = setup();
    let folder = tempfile::tempdir().unwrap();
    let logs = folder.path().join("logs/J2.2");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("script.log"), "start\nstep 4\n").unwrap();
    db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.path().canonicalize().unwrap().to_str()]).unwrap();
    let shown = ask(&mut db, Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false });
    assert!(shown.message.contains("step 4 of 10"));
    assert_eq!(shown.data["jobs"][0]["log"], json!(["script.log", "step 4"]));
    let follow = ask(&mut db, Action::Show { jobs: vec!["J2".into()], lines: None, follow: true });
    assert_eq!(follow.code, 4);
    assert!(follow.message.contains("40%"));
    std::fs::hard_link(logs.join("script.log"), folder.path().join("outside.log")).unwrap();
    let action = Action::Show { jobs: vec!["J2.2".into()], lines: Some(1), follow: false };
    let result = act(
        &mut db,
        BY,
        &Request { context: context(), action },
        &State::default(),
        &Default::default(),
        &mut Delivery::default(),
    );
    assert!(result.unwrap_err().to_string().contains("without links"));
}
