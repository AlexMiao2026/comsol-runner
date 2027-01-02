use super::*;
use crate::queue::{read, timeline};
use comsolq_shared::queue::{JobState, Priority};
use comsolq_shared::work::{Action, Context, Request};

const VICTIM: &str = "J2.2";
const CUTOFF: &str = "J2.3";

fn setup() -> Result<(Connection, Workers, mpsc::Receiver<Control>)> {
    let db = checked();
    db.execute_batch(
        "UPDATE job SET priority=0 WHERE id='J2.3';
         UPDATE job SET priority=3 WHERE id='J2.2';
         INSERT INTO job_input(job_id,class,java_io,patterns) VALUES ('J2.2','Clip.class',0,'[]');
         INSERT INTO run_control(attempt_id,group_name,folder) VALUES (3,'worker','run')",
    )?;
    let run = launch::recover(&db)?.pop().unwrap();
    let (controls, rx) = mpsc::channel();
    let mut workers = Workers::default();
    workers.active.insert(run.attempt, Active { controls, keep: false, stop: None, monitor: run.monitor });
    Ok((db, workers, rx))
}

fn stop(db: &mut Connection, keep: bool) -> Result<()> {
    let request = Request {
        context: Context::owner(),
        action: Action::Stop { jobs: vec![VICTIM.into()], mine: false, waiting_only: false, keep, note: None },
    };
    crate::operations::act(
        db,
        history::By { who: "owner", command: None },
        &request,
        &State::default(),
        &Inputs::default(),
        &mut Default::default(),
        &Default::default(),
    )?;
    Ok(())
}

fn stopped() -> Update {
    Update::End(End { stopped: true, ..End::default() })
}

#[test]
fn handover_is_atomic_and_only_signals_the_selected_worker_once() -> Result<()> {
    let (mut db, mut workers, rx) = setup()?;
    let victims = [VICTIM.into()];
    assert!(!workers.preempt(&mut db, CUTOFF, &[VICTIM.into(), "J1".into()])?);
    assert!(cutoff_holds(&db)?.is_empty());
    for (before, after) in [
        ("UPDATE job SET priority=0 WHERE id='J2.2'", "UPDATE job SET priority=3 WHERE id='J2.2'"),
        ("UPDATE job SET paused_by='owner' WHERE id='J2.3'", "UPDATE job SET paused_by=NULL"),
        ("INSERT INTO setting VALUES ('queue_paused_by','owner')", "DELETE FROM setting"),
        ("UPDATE attempt SET stage='collect' WHERE id=3", "UPDATE attempt SET stage='run' WHERE id=3"),
    ] {
        db.execute_batch(before)?;
        assert!(!workers.preempt(&mut db, CUTOFF, &victims)?);
        db.execute_batch(after)?;
    }
    assert!(rx.try_recv().is_err());
    assert!(workers.preempt(&mut db, CUTOFF, &victims)?);
    assert!(!workers.preempt(&mut db, CUTOFF, &victims)?);
    workers.signal(&db)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Kill)));
    assert!(rx.try_recv().is_err());
    assert_eq!(launch::recover(&db)?.pop().unwrap().stop, Some(true));
    assert_eq!(cutoff_holds(&db)?[VICTIM], CUTOFF);
    assert!(launch::reserve(&mut db, &start(), "Free.", None, None, None)?.is_none());
    assert_eq!(timeline::page(&db, 0)?.total, 2);
    let job = read(&db)?.jobs.into_iter().find(|j| j.id == VICTIM).unwrap();
    assert_eq!((job.state, job.cores, job.start), (JobState::Stopping, Some(8), Some(50.)));
    Ok(())
}

#[test]
fn only_confirmed_stops_retry_at_the_same_position_and_keep_the_original_attempt() -> Result<()> {
    let (mut db, mut workers, _rx) = setup()?;
    assert!(workers.preempt(&mut db, CUTOFF, &[VICTIM.into()])?);
    events::save(&mut db, 3, &stopped())?;
    assert!(matches!(events::save(&mut db, 3, &stopped())?, Change::None));
    assert_eq!(cutoff_holds(&db)?[VICTIM], CUTOFF);
    let job = read(&db)?.jobs.into_iter().find(|j| j.id == VICTIM).unwrap();
    assert_eq!(job.retries_used, 0);
    assert_eq!((job.state, job.priority, job.order, job.start), (JobState::Waiting, Priority::Low, 3, None));
    let first = timeline::page(&db, 0)?.runs.remove(0);
    assert_eq!((&*first.source, &*first.id, first.state), ("Attempt 1", VICTIM, JobState::Stopped));
    assert_eq!((first.start_ms, first.cores, first.priority), (Some(50000), Some(8), Some(Priority::Low)));
    let counts = timeline::counts(&db)?;
    assert_eq!(counts.all.stopped, 1);
    assert_eq!(counts.projects[&first.project].stopped, 1);
    let victim = Start { id: VICTIM.into(), ..start() };
    let reserve = |db: &mut Connection| launch::reserve(db, &victim, "Free.", None, None, None);
    assert!(reserve(&mut db)?.is_none());
    db.execute("UPDATE job SET paused_by='owner' WHERE id=?", [CUTOFF])?;
    assert!(cutoff_holds(&db)?.is_empty());
    db.execute("UPDATE job SET paused_by=NULL WHERE id=?", [CUTOFF])?;
    let run = launch::reserve(&mut db, &start(), "Free.", None, None, None)?.unwrap();
    assert!(reserve(&mut db)?.is_none());
    let done = Update::End(End::default());
    events::save(&mut db, run.attempt, &done)?;
    assert!(cutoff_holds(&db)?.is_empty());
    let retry = reserve(&mut db)?.unwrap();
    assert_eq!((retry.spec.number, retry.monitor.starts, retry.stop), (2, 1, None));
    assert!(reserve(&mut db)?.is_none());
    events::save(&mut db, retry.attempt, &done)?;
    let history = timeline::page(&db, 0)?;
    assert!(history.runs.contains(&first));
    assert_eq!(history.runs.iter().filter(|r| r.id == VICTIM).count(), 2);
    let mut target = crate::shared::database::for_test();
    let by = history::By { who: "owner", command: None };
    let (_, page) = timeline::import(&mut target, by, "Other".into(), history.clone())?;
    let copy = page.unwrap();
    assert_eq!(copy.total, history.total);
    assert!(copy.runs.iter().any(|r| r.source == "Other · Attempt 1" && r.id == VICTIM));
    assert!(timeline::import(&mut target, by, "Other".into(), history)?.1.is_none());
    Ok(())
}

#[test]
fn cancellation_wins_before_or_after_confirmation_without_repeating_the_run() -> Result<()> {
    for (early, keep) in [(true, false), (true, true), (false, false)] {
        let (mut db, mut workers, _rx) = setup()?;
        assert!(workers.preempt(&mut db, CUTOFF, &[VICTIM.into()])?);
        if early {
            stop(&mut db, keep)?;
            assert_eq!(cutoff_holds(&db)?[VICTIM], CUTOFF);
            assert_eq!(launch::recover(&db)?.pop().unwrap().stop, Some(true));
        }
        events::save(&mut db, 3, &stopped())?;
        if !early {
            stop(&mut db, keep)?;
        }
        assert!(cutoff_holds(&db)?.is_empty());
        let job = read(&db)?.jobs.into_iter().find(|j| j.id == VICTIM).unwrap();
        assert_eq!((job.state, job.start), (JobState::Stopped, early.then_some(50.)));
        let history = timeline::page(&db, 0)?;
        assert_eq!(history.runs.iter().filter(|r| r.id == VICTIM && r.start_ms.is_some()).count(), 1);
    }
    Ok(())
}

#[test]
fn a_worker_that_finished_before_the_stop_is_not_restarted() -> Result<()> {
    for error in [None, Some("Cannot verify this process.".into())] {
        let (mut db, mut workers, _rx) = setup()?;
        assert!(workers.preempt(&mut db, CUTOFF, &[VICTIM.into()])?);
        let expected = if error.is_some() { JobState::Failed } else { JobState::Done };
        events::save(&mut db, 3, &Update::End(End { error, ..End::default() }))?;
        assert!(cutoff_holds(&db)?.is_empty());
        let end = timeline::page(&db, 0)?.runs.remove(0);
        assert_eq!((end.source, end.start_ms, end.state), (String::new(), Some(50000), expected));
    }
    Ok(())
}
