use super::*;
use crate::shared::{database, example};
use serde_json::Value;

fn data(answer: Answer) -> Value {
    let Answer::Report(report) = answer else { panic!("expected a change report") };
    report.data
}

#[test]
fn changes_are_scoped_at_the_time_of_the_event_and_survive_restart() -> Result<()> {
    let mut db = example::database();
    let queue = crate::queue::read(&db)?;
    let mut state = State { jobs: queue.jobs, projects: queue.projects, ..State::default() };
    let mut log = Journal::default();
    let project = Some("snap-clip");
    log.record(&mut db, &state)?;
    let first = log.head.clone();
    state.now += 10.;
    state.jobs[0].end = Some(100.);
    log.record(&mut db, &state)?;
    assert_eq!(first, log.head);

    state.jobs.iter_mut().find(|j| j.id == "J1").unwrap().warning = "Check".into();
    log.record(&mut db, &state)?;
    let other = log.head.clone();
    let empty = data(log.read(&db, &state, project, Some(&first))?);
    assert_eq!(empty["events"], json!([]));
    assert_eq!(empty["cursor"], other);
    state.jobs.iter_mut().find(|j| j.id == "J2.3").unwrap().paused = true;
    log.record(&mut db, &state)?;
    let pause = log.head.clone();
    state.now += 5.;
    state.jobs.retain(|job| job.id != "J2.3");
    log.record(&mut db, &state)?;
    let mut restarted = Journal::default();
    restarted.record(&mut db, &state)?;

    let page = data(restarted.read(&db, &state, project, Some(&first))?);
    let events = page["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["cursor"], pause);
    assert_eq!(events[0]["progress"]["now"], 10.);
    assert_eq!(events[0]["progress"]["paused"], 1);
    assert_eq!(events[0]["progress"]["project"], "snap-clip");
    assert_eq!(events[1]["removed"], json!(["J2.3"]));
    assert_eq!(events[1]["progress"]["paused"], 0);
    assert_eq!(events[2]["reset"], "engineRestart");
    assert_eq!(events[2]["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(page["cursor"], restarted.head);
    Ok(())
}

#[test]
fn a_finished_python_member_is_replayed_while_another_is_waiting() -> Result<()> {
    let mut db = example::database();
    db.execute("UPDATE job SET script='force.py',python='{}' WHERE submission_id=2", [])?;
    let queue = crate::queue::read(&db)?;
    let mut state = State { jobs: queue.jobs, projects: queue.projects, ..State::default() };
    let mut journal = Journal::default();
    journal.record(&mut db, &state)?;
    let cursor = journal.head.clone();
    db.execute_batch(
        "UPDATE attempt SET ended_at=99000 WHERE job_id='J2.2';
         UPDATE job SET state='done',ended_at=99000 WHERE id='J2.2';",
    )?;
    state.jobs = crate::queue::read(&db)?.jobs;
    journal.record(&mut db, &state)?;
    let page = data(journal.read(&db, &state, None, Some(&cursor))?);
    let jobs = page["events"][0]["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0]["id"], "J2.2");
    assert_eq!(jobs[0]["runtime"], "python");
    assert_eq!(jobs[0]["state"], "done");
    assert_eq!(jobs[0]["percent"], 100);
    Ok(())
}

#[test]
fn pages_advance_strictly_and_an_expired_cursor_reports_a_gap() -> Result<()> {
    let mut db = database::for_test();
    let mut state = State::default();
    let mut log = Journal::default();
    log.record(&mut db, &state)?;
    let first = log.head.clone();
    for _ in 0..=PAGE {
        state.paused = !state.paused;
        log.record(&mut db, &state)?;
    }
    let page = data(log.read(&db, &state, None, Some(&first))?);
    assert_eq!(page["more"], true);
    assert_eq!(page["events"].as_array().unwrap().len() as i64, PAGE);
    let last = data(log.read(&db, &state, None, page["cursor"].as_str())?);
    assert_eq!(last["more"], false);
    assert_eq!(last["events"].as_array().unwrap().len(), 1);
    assert_eq!(last["events"][0]["cursor"], log.head);
    let idle = data(log.read(&db, &state, None, Some(&log.head))?);
    assert_eq!(idle["events"], json!([]));

    // Jump to the retention boundary without writing thousands of identical events.
    db.execute("UPDATE watch_event SET sequence=? WHERE cursor=?", rusqlite::params![KEEP, log.head])?;
    state.paused = !state.paused;
    log.record(&mut db, &state)?;
    let reset = data(log.read(&db, &state, None, Some(&first))?);
    assert_eq!(reset["events"][0]["type"], "snapshot");
    assert_eq!(reset["events"][0]["reset"], "cursorUnavailable");
    assert_eq!(reset["events"][0]["cursor"], log.head);
    Ok(())
}
