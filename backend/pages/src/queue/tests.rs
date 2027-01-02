use super::*;
use crate::example::Example;
use comsolq_shared::words;
use comsolq_shared::work::{Action, Changes, Choice as Setting, Place, Report};
use serde_json::json;

fn request(next: Next) -> Request {
    let Next::Ask(request) = next else { panic!("No request") };
    request
}

fn action(next: Next, preview: bool) -> Action {
    let Request::Work(work) = request(next) else { panic!("Expected a work request") };
    assert_eq!(work.context.dry_run, preview);
    assert!(work.context.any && work.context.project.is_empty());
    work.action
}

fn report(data: serde_json::Value) -> Answer {
    Answer::Report(Box::new(Report { message: "Done.".into(), data, code: 0, undo: None }))
}

fn command(id: &str, command: QueueCommand) -> QueueIntent {
    QueueIntent::Command { target: Some(id.into()), command }
}

fn edit(controls: &QueueControls, value: QueueEdit) -> QueueIntent {
    QueueIntent::Edit { expected: controls.expected.clone(), value }
}

fn guarded(next: Next) -> (Vec<String>, Changes) {
    let Action::GuardedSet { expected, change } = action(next, false) else { panic!("Expected a guarded edit") };
    (expected.into_iter().map(|job| job.id).collect(), change)
}

fn preview(view: &QueueView) -> &Row {
    let mut rows = view.active.iter().chain(&view.rows).chain(&view.finished).filter(|r| !r.preview.is_empty());
    let row = rows.next().expect("one Queen row is open");
    assert!(rows.next().is_none());
    // Up to five context fields and seven independent memory readings.
    assert!((3..=12).contains(&row.preview.len()));
    let names: HashSet<_> = row.preview.iter().map(|f| &f.name).collect();
    assert_eq!(names.len(), row.preview.len());
    row
}

fn value<'a>(row: &'a Row, name: &str) -> Option<&'a str> {
    row.preview.iter().find(|f| f.name == name).map(|f| f.value.as_str())
}

fn runs(total: u64, offset: usize) -> queue::Timeline {
    let runs = (1..=total)
        .rev()
        .skip(offset)
        .take(60)
        .map(|n| {
            let end_ms = 1_700_000_000_000 + n as i64 * 1000;
            RunRecord {
                python: false,
                experiment: None,
                source: String::new(),
                id: format!("J{n}"),
                name: "Fan cover".into(),
                project: "fan-noise".into(),
                machine: "local".into(),
                machine_name: "Desktop".into(),
                machine_cores: None,
                system: None,
                priority: None,
                cores: Some(1),
                start_ms: Some(end_ms - 145),
                end_ms,
                state: JobState::Done,
                replay: true,
            }
        })
        .collect();
    queue::Timeline { runs, total }
}

fn with_recent_jobs(total: u64) -> State {
    let timeline = runs(total, 0);
    let sample =
        Example::load().state.jobs.into_iter().find(|j| j.state == JobState::Done && j.batch.is_none()).unwrap();
    let jobs = timeline
        .runs
        .iter()
        .map(|run| Job {
            id: run.id.clone(),
            project: run.project.clone(),
            machine: Some(run.machine.clone()),
            start: run.start_ms.map(|ms| ms as f64 / 1000.0),
            ended_at: Some(run.end_ms as f64 / 1000.0),
            ..sample.clone()
        })
        .collect();
    State { timeline, jobs, now: 1_700_000_000.0 + total as f64, ..State::default() }
}

// Keep the full Cargo test names stable for existing exact filters.
include!("tests/editing.rs");
include!("tests/reordering.rs");
include!("tests/history.rs");
include!("tests/pagination.rs");
include!("tests/timeline.rs");
include!("tests/desktop.rs");
