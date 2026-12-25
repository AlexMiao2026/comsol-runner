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

fn edit(id: &str, value: QueueEdit) -> QueueIntent {
    QueueIntent::Edit { target: Some(id.into()), value }
}

fn preview(view: &QueueView) -> &Row {
    let mut rows = view.active.iter().chain(&view.rows).chain(&view.finished).filter(|r| !r.preview.is_empty());
    let row = rows.next().expect("one Queen row is open");
    assert!(rows.next().is_none());
    assert!((3..=5).contains(&row.preview.len()));
    row
}

fn value<'a>(row: &'a Row, name: &str) -> Option<&'a str> {
    row.preview.iter().find(|f| f.name == name).map(|f| f.value.as_str())
}

#[test]
fn queen_preview_tracks_measured_peak_and_the_current_attempt_only() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let index = state.jobs.iter().position(|j| j.id == "J141").unwrap();
    let open = QueueIntent::Open { id: "J141".into() };
    let show = request(page.act(open.clone(), &state));
    let measured = |peak| report(json!({"jobs":[{"id":"J141", "log":[], "peakMemory":peak}]}));
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("—"));
    assert_eq!(value(preview(&view), "File"), Some("FanCover.java"));
    assert_eq!(value(preview(&view), "Progress"), Some("Frequency 61 of 98"));
    assert!(page.answered(&show, &measured(5.6)));
    state.jobs[index].in_use.as_mut().unwrap().memory = 5.0;
    assert_eq!(page.refresh(&state), Next::Draw);
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("5.6 GB"));
    assert_eq!(value(preview(&view), "Live RAM"), Some("5 GB"));
    state.jobs[index].in_use.as_mut().unwrap().memory = 7.2;
    assert_eq!(request(page.refresh(&state)), show);
    assert!(page.answered(&show, &measured(7.5)));
    assert_eq!(value(preview(&page.view(&state)), "Peak RAM"), Some("7.5 GB"));
    state.jobs[index].start = Some(state.now - 1.0);
    state.jobs[index].stage = "Building the mesh".into();
    assert_eq!(request(page.refresh(&state)), show);
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("—"));
    assert_eq!(value(preview(&view), "Progress"), Some("Building the mesh"));
    assert_eq!(page.act(open, &state), Next::Draw);
    assert!(page.answered(&show, &measured(9.9)));
    assert!(page.view(&state).active.iter().all(|row| row.preview.is_empty()));
    assert!(page.list(&state).rows.iter().all(|row| row.preview.is_empty()));
}

#[test]
fn editing_a_waiting_selection_refreshes_events_once_per_change() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let index = state.jobs.iter().position(|j| j.id == "J145").unwrap();
    let show = request(page.act(QueueIntent::Open { id: "J145".into() }, &state));
    let answer = |event| report(json!({"jobs":[{"id":"J145", "log":[], "events":[event]}]}));
    assert!(page.answered(&show, &answer("Submitted")));
    for change in ["Cores", "Priority", "Pause"] {
        let job = &mut state.jobs[index];
        match change {
            "Cores" => job.set.cores = Some(3),
            "Priority" => job.priority = queue::Priority::Low,
            _ => job.paused = !job.paused,
        }
        assert_eq!(request(page.refresh(&state)), show);
        assert!(page.answered(&show, &answer(change)));
        assert_eq!(page.refresh(&state), Next::Draw);
        let view = page.view(&state);
        assert_eq!(preview(&view).detail.as_ref().unwrap().facts.as_ref().unwrap().events, [change]);
    }
}

#[test]
fn finished_clips_reveal_their_own_run_even_after_collapsing_finished() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let open = QueueIntent::Open { id: "J142.1".into() };
    page.act(QueueIntent::ToggleFinished, &state);
    let show = request(page.act(open.clone(), &state));
    let result = report(json!({"jobs":[{"id":"J142.1", "log":[], "peakMemory":3.6}]}));
    assert!(page.answered(&show, &result));
    let view = page.view(&state);
    assert!(!view.collapsed);
    assert_eq!(preview(&view).id, "J142.1");
    assert_eq!(value(preview(&view), "Peak RAM"), Some("3.6 GB"));
    assert!(view.schedule.lanes.iter().flat_map(|l| l.clips.iter().chain(&l.progress)).all(|c| c.menu.is_none()));
    page.act(QueueIntent::ToggleFinished, &state);
    page.act(open.clone(), &state);
    let view = page.view(&state);
    assert!(!view.collapsed);
    assert_eq!(preview(&view).id, "J142.1");
    page.act(open, &state);
    assert!(page.view(&state).finished.iter().all(|row| row.preview.is_empty()));
    page.act(QueueIntent::Open { id: "J139".into() }, &state);
    let failed = page.view(&state);
    assert!(value(preview(&failed), "Note").unwrap().contains("did not converge"));
    assert_eq!(value(preview(&failed), "Peak RAM"), Some("—"));
}

#[test]
fn jobs_batches_and_runs_edit_only_the_right_fields_and_runs() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let open = page.act(QueueIntent::Open { id: "J142.15".into() }, &state);
    assert!(matches!(action(open, false), Action::Show { jobs, lines: Some(_), .. } if jobs == ["J142.15"]));
    let view = page.view(&state);
    let row = view.rows.iter().find(|r| r.id == "J142").unwrap();
    assert!(row.movable);
    let kinds = |controls: &QueueControls| controls.fields.iter().map(|f| f.kind).collect::<Vec<_>>();
    use QueueFieldKind::{Cores, Machine, Memory as Ram, Priority};
    assert_eq!(kinds(&row.controls), [Machine, Cores, Ram, Priority]);
    let controls = &row.detail.as_ref().unwrap().controls;
    assert_eq!(controls.target.as_deref(), Some("J142.15"));
    assert_eq!(kinds(controls), [Machine, Cores, Ram, Priority]);
    let set = page.act(edit("J142", QueueEdit::Cores { count: None }), &state);
    let Action::Set { jobs, change } = action(set, false) else { panic!() };
    assert_eq!(jobs, (14..=24).map(|i| format!("J142.{i}")).collect::<Vec<_>>());
    assert_eq!(change, Changes { cores: Some(Setting::Auto), ..Default::default() });
    let set = page.act(edit("J142.15", QueueEdit::Memory { gb: Some(12) }), &state);
    let Action::Set { jobs, change } = action(set, false) else { panic!() };
    assert_eq!(jobs, ["J142.15"]);
    assert_eq!(change.memory, Some(Setting::Fixed(12)));
    assert_eq!(page.act(edit("J142.13", QueueEdit::Low), &state), Next::Draw);
    let set = page.act(edit("J142", QueueEdit::Keep { keep: true }), &state);
    let Action::Set { jobs, change } = action(set, false) else { panic!() };
    assert_eq!(jobs.len(), 11);
    assert_eq!(change.keep_model, Some(true));
}

#[test]
fn waiting_columns_use_the_capacity_pass_and_visible_priority_boundaries() {
    let mut state = Example::load().state;
    let plan = |id: &str| queue::Candidate { id: id.into(), machine: "mac".into(), cores: 12, memory: 16, gpu: false };
    state.next_up = vec![plan("J145"), plan("J142.14"), plan("J142.15")];
    let mut page = Memory::default();
    let view = page.view(&state);
    let [first, single, batch, other, ..] = view.rows.as_slice() else { panic!() };
    assert!(!first.boundary && single.boundary && batch.boundary && !other.boundary);
    assert_eq!(first.next_up, "—");
    assert_eq!(single.next_up, "Mac");
    assert_eq!(single.memory, "Auto ~16 GB");
    assert_eq!(single.cores, "12");
    assert_eq!(single.gpu_text, "Auto");
    assert_eq!(
        single.controls.fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(),
        ["Platform", "CPU cores", "Memory", "GPU", "Priority"]
    );
    assert!(single.controls.fields.last().unwrap().hint.contains("interrupt"));
    assert_eq!(batch.next_up, "2 of 11");
    assert!(batch.next_hint.contains("J142.15 could run next on Mac"));
    assert_eq!(batch.gpu_text, "—");
    assert_eq!(batch.memory, "Auto");
    assert_eq!(batch.cores, "Auto");
    page.act(QueueIntent::Open { id: first.id.clone() }, &state);
    let detail = page.view(&state).rows.remove(0).detail.unwrap();
    let facts = detail.facts.unwrap();
    assert!(facts.run.iter().any(|f| f.name == "Memory request" && f.value == "Auto"));
    assert!(facts.remark.unwrap().text.contains("Interrupted jobs restart from scratch."));
    page.act(QueueIntent::Find { text: "J142".into() }, &state);
    assert!(!page.view(&state).rows[0].boundary);
}

#[test]
fn next_up_links_to_visible_rows_and_keeps_the_selected_run_when_a_batch_splits() {
    let mut state = Example::load().state;
    state.next_up = ["J145", "J142.14", "J142.15"]
        .map(|id| queue::Candidate { id: id.into(), machine: "mac".into(), cores: 2, memory: 4, gpu: false })
        .into();
    let mut page = Memory::default();
    let clips = |view: QueueView| view.schedule.lanes.into_iter().find(|lane| lane.id == "mac").unwrap().next_up;
    let initial = clips(page.view(&state));
    assert_eq!(initial.iter().map(|c| c.entry.as_str()).collect::<Vec<_>>(), ["J145", "J142", "J142"]);
    let menu = initial[2].menu.as_ref().unwrap();
    assert_eq!(menu.target.as_deref(), Some("J142.15"));
    assert!(!menu.fields.iter().any(|f| f.kind == QueueFieldKind::Gpu));
    let cores = menu.fields.iter().find(|f| f.kind == QueueFieldKind::Cores).unwrap();
    for n in [3, 5, 6] {
        let value = cores.options.iter().find(|o| o.name == n.to_string()).unwrap().edit.clone().unwrap();
        let set = page.act(QueueIntent::Edit { target: menu.target.clone(), value }, &state);
        let Action::Set { jobs, change } = action(set, false) else { panic!() };
        assert_eq!(jobs, ["J142.15"]);
        assert_eq!(change.cores, Some(Setting::Fixed(n)));
    }
    page.act(QueueIntent::Open { id: initial[2].entry.clone() }, &state);
    let batch = page.view(&state);
    assert_eq!(value(preview(&batch), "Batch"), Some("11 runs queued"));
    assert_eq!(value(preview(&batch), "Peak RAM"), None);
    page.act(QueueIntent::Open { id: initial[2].job.clone() }, &state);
    page.act(QueueIntent::Find { text: "J142.15".into() }, &state);
    let grouped = page.view(&state);
    assert_eq!(value(preview(&grouped), "Run"), Some("J142.15"));
    assert_eq!(value(preview(&grouped), "Note"), Some("Waiting for resources."));
    assert!(value(preview(&grouped), "Parameters").unwrap().contains("gap=1.10 mm"));
    let [row] = grouped.rows.as_slice() else { panic!() };
    assert_eq!(row.id, "J142");
    let detail = row.detail.as_ref().unwrap();
    let picked = detail.runs.as_ref().unwrap().tiles.iter().find(|tile| tile.picked).unwrap();
    assert_eq!(picked.run, "J142.15");
    let mut selected = initial[2].clone();
    selected.picked = true;
    assert_eq!(clips(grouped), [selected.clone()]);

    state.jobs.iter_mut().find(|job| job.id == "J142.15").unwrap().priority = queue::Priority::High;
    let split = page.view(&state);
    assert_eq!(preview(&split).id, "J142.15");
    let [row] = split.rows.as_slice() else { panic!() };
    assert_eq!(row.id, "J142.15");
    assert!(row.detail.as_ref().unwrap().runs.is_none());
    let split = clips(split);
    let [clip] = split.as_slice() else { panic!() };
    assert_eq!(clip.entry, selected.job);
    assert_eq!(clip.job, selected.job);
    assert!(clip.picked && clip.top == selected.top);
    page.act(QueueIntent::Open { id: "J142.15".into() }, &state);
    let closed = page.view(&state);
    assert!(closed.rows[0].detail.is_none() && !clips(closed)[0].picked);
}

#[test]
fn mixed_values_are_explicit_and_unusual_fixed_values_remain_selected() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let run = state.jobs.iter_mut().find(|j| j.id == "J147.1").unwrap();
    run.set.cores = Some(7);
    run.set.memory = Some(13);
    run.set.machine = None;
    run.keep_model = Some(true);
    page.act(QueueIntent::Open { id: "J147.1".into() }, &state);
    let view = page.view(&state);
    let row = view.rows.iter().find(|r| r.id == "J147").unwrap();
    for field in &row.controls.fields {
        let choice = field.options.iter().find(|o| o.picked).unwrap();
        match field.kind {
            QueueFieldKind::Cores | QueueFieldKind::Memory => {
                assert!(choice.edit.is_none() && choice.name == "Different")
            }
            QueueFieldKind::Machine => assert_eq!(choice.name, "Any"),
            QueueFieldKind::Priority => assert_eq!(choice.name, "Mid"),
            _ => panic!(),
        }
    }
    let controls = &row.detail.as_ref().unwrap().controls;
    let selected = |kind| {
        controls.fields.iter().find(|f| f.kind == kind).unwrap().options.iter().find(|o| o.picked).unwrap().name.clone()
    };
    assert_eq!(selected(QueueFieldKind::Cores), "7 cores");
    assert_eq!(selected(QueueFieldKind::Memory), "13 GB");
    page.act(QueueIntent::Pick { run: "J147.1".into() }, &state);
    let row = page.view(&state).rows.into_iter().find(|row| row.id == "J147").unwrap();
    let controls = row.detail.unwrap().controls;
    assert!(controls.keep.unwrap().mixed);
    assert_eq!(controls.target.as_deref(), Some("J147"));
}

#[test]
fn select_all_respects_the_filter_and_changes_only_live_runs() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    page.act(QueueIntent::Find { text: "J142".into() }, &state);
    page.act(QueueIntent::TickAll { ticked: true }, &state);
    let view = page.view(&state);
    assert_eq!(view.bulk.unwrap().text, "1 ticked, 11 runs");
    assert!(view.tick_all.unwrap().checked);
    page.act(QueueIntent::Find { text: String::new() }, &state);
    page.act(QueueIntent::Tick { id: "J145".into(), ticked: true }, &state);
    assert!(page.view(&state).tick_all.unwrap().mixed);
    let set = page.act(QueueIntent::Edit { target: None, value: QueueEdit::Gpu { on: Some(true) } }, &state);
    let Action::Set { jobs, change } = action(set, false) else { panic!() };
    assert_eq!(jobs, ["J145"]);
    assert_eq!(change.gpu, Some(Setting::Fixed(queue::Gpu::On)));
    let set = page.act(QueueIntent::Edit { target: None, value: QueueEdit::High }, &state);
    let Action::Set { jobs, change } = action(set, false) else { panic!() };
    assert_eq!(jobs.len(), 12);
    assert_eq!(change.priority, Some(queue::Priority::High));
    for job in state.jobs.iter_mut().filter(|j| j.submission() == "J142") {
        job.state = JobState::Done;
    }
    assert_eq!(page.view(&state).bulk.unwrap().text, "1 ticked");
    page.act(QueueIntent::TickAll { ticked: false }, &state);
    assert!(page.view(&state).bulk.is_none());
}

#[test]
fn mixed_targets_priorities_and_held_retries_are_not_edited_with_siblings() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let held = state.jobs.iter_mut().find(|j| j.id == "J143.3").unwrap();
    held.restart_after = Some("J146".into());
    held.why = "Restarts after J146.".into();
    let view = page.view(&state);
    assert_eq!(view.rows.iter().find(|r| r.id == "J143.3").unwrap().progress.text, "Restarts after J146.");
    assert!(!view.rows.iter().any(|r| r.id == "J147"));
    let Action::Set { jobs, .. } = action(page.act(edit("J143", QueueEdit::High), &state), false) else { panic!() };
    assert_eq!(jobs, (4..=12).map(|n| format!("J143.{n}")).collect::<Vec<_>>());
    page.act(QueueIntent::Tick { id: "J143.3".into(), ticked: true }, &state);
    let Action::Set { jobs, .. } =
        action(page.act(QueueIntent::Edit { target: None, value: QueueEdit::Low }, &state), false)
    else {
        panic!()
    };
    assert_eq!(jobs, ["J143.3"]);
    state.jobs.iter_mut().find(|j| j.id == "J143.4").unwrap().priority = queue::Priority::High;
    assert!(!page.view(&state).rows.iter().any(|r| r.id == "J143"));
}

#[test]
fn pause_resume_start_next_remove_and_again_keep_their_scope() {
    use QueueCommand::*;
    let mut state = Example::load().state;
    let mut page = Memory::default();
    state.jobs.iter_mut().find(|j| j.id == "J142.15").unwrap().paused = true;
    let run = |page: &mut Memory, id, cmd| action(page.act(command(id, cmd), &state), false);
    assert!(matches!(run(&mut page, "J142", Resume), Action::Pause { jobs, paused: false } if jobs == ["J142.15"]));
    assert!(matches!(run(&mut page, "J142", Pause), Action::Pause { jobs, paused: true } if jobs.len() == 10));
    assert!(
        matches!(run(&mut page, "J142", StartNext), Action::Move { jobs, place: Place::First, priority: None, expected: None, machine: None }
        if jobs.len() == 10 && jobs[0] == "J142.14")
    );
    assert!(matches!(run(&mut page, "J142", Remove), Action::Stop { jobs, waiting_only: true, .. }
        if jobs == (14..=24).map(|i| format!("J142.{i}")).collect::<Vec<_>>()));
    assert_eq!(page.act(command("J142.13", Remove), &state), Next::Draw);
    assert_eq!(page.act(command("J142", Again), &state), Next::Draw);
    assert!(matches!(run(&mut page, "J142.1", Again), Action::Again { jobs, .. } if jobs == ["J142.1"]));
    assert!(
        matches!(run(&mut page, "J147.1", Remove), Action::Stop { jobs, mine: false, waiting_only: true, .. } if jobs == ["J147.1"])
    );
    assert!(page.view(&state).stop.is_none());
}

#[test]
fn stopping_needs_a_fresh_confirmation_with_the_same_jobs() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let ask = command("J142", QueueCommand::Stop);
    let confirm = QueueIntent::ConfirmStop { keep: false, note: "  Check the gap  ".into() };
    assert_eq!(page.act(ask.clone(), &state), Next::Draw);
    let stop = page.view(&state).stop.unwrap();
    assert_eq!(stop.title, "Stop 12 runs?");
    assert!(stop.text.contains("11 waiting"));
    page.act(QueueIntent::CancelStop, &state);
    assert_eq!(page.act(confirm.clone(), &state), Next::Draw);
    page.act(ask.clone(), &state);
    state.jobs.iter_mut().find(|j| j.id == "J142.15").unwrap().state = JobState::Running;
    assert_eq!(page.act(confirm.clone(), &state), Next::Draw);
    page.act(ask, &state);
    let Action::Stop { jobs, keep, note, waiting_only: false, .. } = action(page.act(confirm, &state), false) else {
        panic!()
    };
    assert_eq!(jobs.len(), 12);
    assert!(!keep && note.as_deref() == Some("Check the gap"));
    page.act(command("J141", QueueCommand::Stop), &state);
    let confirm = QueueIntent::ConfirmStop { keep: true, note: " ".into() };
    assert!(
        matches!(action(page.act(confirm, &state), false), Action::Stop { jobs, keep: true, note: None, .. } if jobs == ["J141"])
    );
}

#[test]
fn arrows_and_row_drop_use_the_first_or_last_waiting_run() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let next = page.act(QueueIntent::Step { id: "J145".into(), down: true }, &state);
    assert!(
        matches!(action(next, false), Action::Move { jobs, place: Place::After(anchor), .. } if jobs == ["J145"] && anchor == "J142.24")
    );
    let drag = QueueIntent::DragRow { id: "J148".into(), anchor: "J143".into(), after: false };
    let preview = page.act(drag.clone(), &state);
    assert!(
        matches!(action(preview, true), Action::Move { jobs, place: Place::Before(anchor), .. } if jobs == ["J148"] && anchor == "J143.3")
    );
    assert_eq!(page.act(drag, &state), Next::Draw);
    let shown = page.view(&state).preview.unwrap();
    assert_eq!((shown.id.as_str(), shown.anchor.as_str(), shown.after), ("J148", "J143", false));
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
    let next = page.act(QueueIntent::Step { id: "J143".into(), down: false }, &state);
    assert!(
        matches!(action(next, false), Action::Move { jobs, place: Place::Before(anchor), .. } if jobs.len() == 10 && anchor == "J142.14")
    );
}

#[test]
fn the_two_sides_of_a_boundary_adopt_different_priorities() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let drag = |anchor: &str, after| QueueIntent::DragRow { id: "J148".into(), anchor: anchor.into(), after };
    let high = page.act(drag("J145", false), &state);
    assert!(matches!(action(high, true), Action::Move { priority: Some(queue::Priority::High), .. }));
    let cutoff = request(page.act(drag("J146", true), &state));
    let answer = report(json!({"jobs":["J148"],"priority":"cutoff","place":2}));
    assert!(page.answered(&cutoff, &answer));
    let preview = page.view(&state).preview.unwrap();
    assert_eq!((preview.id.as_str(), preview.anchor.as_str(), preview.after), ("J148", "J146", true));
    assert_eq!(preview.text, "Cutoff · Place 2");
    assert!(preview.warning.contains("interrupt") && preview.ready);
    state.jobs.iter_mut().find(|job| job.id == "J147.1").unwrap().set.machine = None;
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
    let next = page.act(QueueIntent::Step { id: "J145".into(), down: false }, &state);
    assert!(matches!(action(next, false), Action::Move { priority: Some(queue::Priority::Cutoff), .. }));
}

#[test]
fn only_the_latest_accepted_reorder_is_committed() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let drag = |after| QueueIntent::DragRow { id: "J145".into(), anchor: "J147.1".into(), after };
    let first = request(page.act(drag(false), &state));
    let latest = request(page.act(drag(true), &state));
    let priority = state.jobs.iter().find(|job| job.id == "J147.1").unwrap().priority;
    let answer = report(json!({"jobs":["J145"], "priority": priority, "place": 14}));
    assert!(page.answered(&first, &answer));
    assert!(!page.view(&state).preview.unwrap().ready);
    assert!(page.answered(&latest, &answer));
    let view = page.view(&state);
    assert!(view.preview.unwrap().ready);
    assert!(view.schedule.lanes.iter().flat_map(|lane| &lane.clips).all(|clip| clip.job != "J145"));
    state.now += 1.0;
    let drop = action(page.act(QueueIntent::Drop, &state), false);
    assert_eq!(drop, action(Next::Ask(latest), true));
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);

    let next = request(page.act(drag(false), &state));
    page.answered(&next, &answer);
    state.jobs.iter_mut().find(|job| job.id == "J145").unwrap().state = JobState::Running;
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
}

#[test]
fn cancelled_failed_and_unrelated_answers_never_commit() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let drag = QueueIntent::DragRow { id: "J147.1".into(), anchor: "J145".into(), after: false };
    let query = request(page.act(drag.clone(), &state));
    assert!(!page.answered(&Request::State, &Answer::refused("Other failure.")));
    assert!(page.answered(&query, &Answer::refused("There is no place.")));
    assert!(page.view(&state).preview.unwrap().bad);
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
    let query = request(page.act(drag, &state));
    page.act(QueueIntent::CancelDrag, &state);
    assert!(page.answered(&query, &report(json!({"jobs":["J147.1"]}))));
    assert!(page.view(&state).preview.is_none());
    assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
}

#[test]
fn opening_and_switching_runs_refreshes_log_and_events_without_stale_text() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let first = request(page.act(QueueIntent::Open { id: "J142.14".into() }, &state));
    let second = request(page.act(QueueIntent::Pick { run: "J142.13".into() }, &state));
    let result = |id, line| report(json!({"jobs":[{"id":id, "log":[line], "events":["Paused"], "peakMemory":2.4}]}));
    assert!(page.answered(&second, &result("J142.13", "Solving")));
    assert!(page.answered(&first, &result("J142.14", "Do not show")));
    let view = page.view(&state);
    assert!(view.rows.iter().all(|row| row.detail.is_none()));
    let selected = view.selected.unwrap();
    assert_eq!(selected.id, "J142.13");
    assert!(selected.ticked.is_none() && !selected.movable);
    assert_eq!(selected.controls.buttons[0].command, QueueCommand::Stop);
    let facts = selected.detail.unwrap().facts.unwrap();
    assert_eq!(facts.log, "Solving");
    assert_eq!(facts.events, ["Paused"]);
    assert!(facts.run.iter().any(|f| f.name == "Peak memory" && f.value == "2.4 GB"));
    state.now += 2.0;
    assert_eq!(page.refresh(&state), Next::Draw);
    state.jobs.iter_mut().find(|j| j.id == "J142.13").unwrap().percent += 1;
    assert_eq!(request(page.refresh(&state)), second);
    assert_eq!(page.act(QueueIntent::Pick { run: "J142.13".into() }, &state), Next::Draw);
    assert!(page.answered(&second, &Answer::refused("Old log.")));
    assert_eq!(page.refresh(&state), Next::Draw);
}

#[test]
fn history_is_filtered_at_source_and_old_batches_still_open_and_run_again() {
    let state = Example::load().state;
    let mut page = Memory::default();
    page.act(QueueIntent::Find { text: "J100".into() }, &state);
    let query = request(page.act(QueueIntent::AllEnded, &state));
    assert!(
        matches!(action(Next::Ask(query.clone()), false), Action::History { search: Some(text), .. } if text == "J100")
    );
    let old = |id, gap| {
        json!({
            "id":id, "state":"done", "name":"Rings", "file":"Ring.java", "project":"fan-noise", "agent":"Codex",
            "params":{"gap":gap},"priority":"medium", "start": state.now-400.0, "endedAt":state.now-80.0,
            "memory":1.2, "machine":"win", "cores":2
        })
    };
    let response = report(json!({"jobs":[old("J100.1","1[mm]"),old("J100.2","2[mm]")]}));
    page.act(QueueIntent::Find { text: "J140".into() }, &state);
    assert!(page.answered(&query, &response));
    assert!(!page.list(&state).rows.iter().any(|r| r.id == "J100"));
    page.act(QueueIntent::Find { text: "J100".into() }, &state);
    page.act(QueueIntent::AllEnded, &state);
    assert!(page.answered(&query, &response));
    let row = page.list(&state).rows.pop().unwrap();
    assert_eq!(row.id, "J100");
    assert_eq!(row.params[0].value, "1, 2 mm");
    assert_eq!(row.controls.buttons[0].command, QueueCommand::Again);
    let open = page.act(QueueIntent::Open { id: "J100.2".into() }, &state);
    assert!(matches!(action(open, false), Action::Show { jobs, .. } if jobs == ["J100.2"]));
    assert!(page.list(&state).rows[0].detail.as_ref().unwrap().runs.as_ref().unwrap().tiles[1].picked);
    let again = page.act(command("J100", QueueCommand::Again), &state);
    assert!(matches!(action(again, false), Action::Again { jobs, .. } if jobs == ["J100.1", "J100.2"]));
}

#[test]
fn a_preview_for_a_different_or_unchanged_queue_cannot_be_applied() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let drag = QueueIntent::DragRow { id: "J146".into(), anchor: "J145".into(), after: false };
    for answer in [
        report(json!({"jobs":["J145"], "priority":"high", "place": 1})),
        report(json!({"jobs":["J146"], "priority":"cutoff", "place": 1})),
        report(json!({"jobs":["J146"], "priority":"high", "place": 0})),
        report(json!({"jobs":[]})),
        report(json!({})),
    ] {
        let query = request(page.act(drag.clone(), &state));
        assert!(page.answered(&query, &answer));
        assert!(!page.view(&state).preview.unwrap().ready);
        assert_eq!(page.refresh(&state), Next::Draw);
        assert_eq!(page.act(QueueIntent::Drop, &state), Next::Draw);
    }
}

#[test]
fn history_pages_skip_live_duplicates_and_keep_the_original_folder_of_a_run() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let history = request(page.act(QueueIntent::AllEnded, &state));
    let jobs = (79..=140)
        .rev()
        .map(|n| {
            json!({
                "id": format!("J{n}"), "state":"done","name":"Ring","file":"Ring.java",
                "project":"fan-noise","agent":"Codex","params":{},"priority":"high","endedAt": state.now-400.0
            })
        })
        .collect::<Vec<_>>();
    page.answered(&history, &report(json!({"jobs":jobs})));
    let view = page.list(&state);
    assert_eq!(view.rows.iter().filter(|row| row.id == "J140").count(), 1);
    assert!(view.rows.iter().any(|row| row.id == "J79"));
    assert!(view.more.is_empty());
    let files = page.act(QueueIntent::Files { job: "J142.14".into() }, &state);
    assert_eq!(files, Next::Show(PageName::Files, "J142".into()));
}

fn runs(total: u64, offset: usize) -> queue::Timeline {
    let runs = (1..=total)
        .rev()
        .skip(offset)
        .take(60)
        .map(|n| {
            let end_ms = 1_700_000_000_000 + n as i64 * 1000;
            RunRecord {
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

#[test]
fn only_missing_local_runs_load_once_and_keep_search_logs_files_and_rerun() {
    let state = with_recent_jobs(64);
    let mut page = Memory::default();
    let timeline = request(page.refresh(&state));
    let mut older = runs(64, 60);
    let id = "J4.2";
    for (run, source) in older.runs.iter_mut().zip(["", "Attempt 1", "Studio"]) {
        run.id = id.into();
        run.source = source.into();
    }
    assert!(page.answered(&timeline, &report(json!(older))));
    let metadata = request(page.refresh(&state));
    assert!(matches!(action(Next::Ask(metadata.clone()), false),
        Action::Show { jobs, lines: None, follow: false } if jobs == [id, "J1"]));
    assert_eq!(page.refresh(&state), Next::Draw);
    let old = |number| {
        json!({
            "id":number, "state":"done", "name":"Fan cover", "file":"Housing.java", "project":"fan-noise",
            "agent":"Codex", "params":{"spacing":"42[mm]"}, "priority":"medium", "machine":"local", "cores":1,
            "endedAt":1700000004.0, "start":1700000003.855
        })
    };
    // J1 was replaced by J65. Its record stays read-only.
    assert!(page.answered(&metadata, &report(json!({"jobs":[old(id),old("J65")]}))));
    assert_eq!(page.refresh(&state), Next::Draw);
    let view = page.view(&state);
    assert_eq!(view.finished.len(), 64);
    assert_eq!(view.finished.iter().filter(|row| row.archive).count(), 3);
    for row in view.finished.iter().filter(|row| row.archive) {
        assert_eq!(page.act(QueueIntent::Open { id: row.id.clone() }, &state), Next::Draw);
        assert_eq!(page.act(command(&row.id, QueueCommand::Again), &state), Next::Draw);
        assert_eq!(page.act(QueueIntent::Files { job: row.id.clone() }, &state), Next::Draw);
    }
    for text in ["Housing.java", "spacing 42"] {
        page.act(QueueIntent::Find { text: text.into() }, &state);
        let view = page.view(&state);
        let [row] = view.finished.as_slice() else { panic!() };
        let [clip] = view.schedule.lanes[0].clips.as_slice() else { panic!() };
        assert!(!row.archive && !clip.archive && row.id == id && clip.job == id);
        assert_eq!(row.controls.buttons[0].command, QueueCommand::Again);
    }
    let log = request(page.act(QueueIntent::Open { id: id.into() }, &state));
    assert!(matches!(action(Next::Ask(log.clone()), false), Action::Show { jobs, lines: Some(_), .. } if jobs == [id]));
    assert!(page.answered(&log, &report(json!({"jobs":[{"id":id, "log":["Finished"]}]}))));
    let view = page.view(&state);
    assert_eq!(view.finished[0].detail.as_ref().unwrap().facts.as_ref().unwrap().log, "Finished");
    assert!(view.schedule.lanes[0].clips[0].picked);
    assert_eq!(page.act(QueueIntent::Files { job: id.into() }, &state), Next::Show(PageName::Files, "J4".into()));
    assert!(matches!(action(page.act(command(id, QueueCommand::Again), &state), false),
        Action::Again { jobs, .. } if jobs == [id]));
}

#[test]
fn project_choice_switches_and_resets_the_same_jobs_in_counts_rows_and_slots() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let all = page.view(&state);
    for project in ["fan-noise", "layer-stack", "snap-clip"] {
        page.act(QueueIntent::Project { name: project.into() }, &state);
        let shown = page.view(&state);
        let choices = shown.projects.iter().filter(|p| p.choice.picked).map(|p| p.choice.name.as_str());
        assert_eq!(choices.collect::<Vec<_>>(), [project]);
        assert!(shown.active.iter().chain(&shown.rows).chain(&shown.finished).all(|row| row.project == project));
        for count in &shown.counts {
            let expected = state.jobs.iter().filter(|job| job.project == project && fits(count.look, job)).count();
            assert_eq!(count.jobs, expected as u64);
        }
        for (lane, original) in shown.schedule.lanes.iter().zip(&all.schedule.lanes) {
            for (visible, source) in [
                (&lane.clips, &original.clips),
                (&lane.progress, &original.progress),
                (&lane.next_up, &original.next_up),
            ] {
                let expected = source
                    .iter()
                    .filter(|clip| state.jobs.iter().any(|job| job.project == project && job.id == clip.job));
                assert!(visible.iter().eq(expected));
            }
        }
    }
    page.act(QueueIntent::Project { name: String::new() }, &state);
    assert_eq!(page.view(&state), all);
    page.act(QueueIntent::Project { name: "fan-noise".into() }, &state);
    let mut other = state.clone();
    other.projects.retain(|name| name != "fan-noise");
    other.jobs.retain(|job| job.project != "fan-noise");
    other.timeline = queue::Timeline::default();
    let cleared = page.view(&other);
    assert!(!cleared.rows.is_empty() && cleared.projects.iter().all(|p| !p.choice.picked));
}

#[test]
fn an_imported_project_outside_the_loaded_pages_has_its_full_counts_and_reaches_its_first_run() {
    let mut state = with_recent_jobs(181);
    let name = "motor-mount";
    state.run_counts = Some(queue::RunCounts { done: 180, failed: 1, stopped: 0 });
    state.project_counts.insert("fan-noise".into(), queue::RunCounts { done: 179, failed: 0, stopped: 0 });
    state.project_counts.insert(name.into(), queue::RunCounts { done: 1, failed: 1, stopped: 0 });
    let mut page = Memory::default();
    let all = page.view(&state);
    assert!(all.projects.iter().any(|p| p.choice.name == name));
    assert_eq!(all.timeline.title, "Run history · 181");
    let query = request(page.act(QueueIntent::Project { name: name.into() }, &state));
    let selected = page.view(&state);
    assert_eq!(selected.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 1, 1, 0]);
    assert_eq!(selected.timeline.title, "Run history · 2");
    assert!(selected.finished.is_empty() && selected.timeline.more.is_empty());
    assert_eq!(query, queue::Request::Timeline { offset: 60 }.into());
    assert!(page.answered(&query, &report(json!(runs(181, 60)))));
    let query = request(page.first_project_run(&state));
    assert_eq!(query, queue::Request::Timeline { offset: 120 }.into());
    let mut third = runs(181, 120);
    for run in &mut third.runs[..2] {
        run.source = "Other".into();
        run.project = name.into();
    }
    third.runs[0].state = JobState::Failed;
    assert!(page.answered(&query, &report(json!(third))));
    assert_eq!(page.first_project_run(&state), Next::Draw);
    let shown = page.view(&state);
    assert_eq!(shown.counts, selected.counts);
    assert_eq!(shown.finished.len(), 2);
    assert_eq!(shown.schedule.lanes[0].clips.len(), 2);
    assert!(shown.timeline.more.is_empty());
    page.act(QueueIntent::Project { name: String::new() }, &state);
    let reset = page.view(&state);
    assert_eq!(reset.counts, all.counts);
    assert!(!reset.timeline.more.is_empty());
}

#[test]
fn opening_the_queue_loads_the_second_page_once_and_reports_the_full_counts() {
    let counts = queue::RunCounts { done: 73, failed: 1, stopped: 1 };
    let mut state = State { run_counts: Some(counts), ..with_recent_jobs(75) };
    let mut page = Memory::default();
    let query = request(page.refresh(&state));
    assert_eq!(query, queue::Request::Timeline { offset: 60 }.into());
    assert_eq!(page.refresh(&state), Next::Draw);
    let before = page.view(&state);
    assert_eq!(before.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 73, 1, 1]);
    let mut older = runs(75, 60);
    older.runs[0].state = JobState::Failed;
    older.runs[1].state = JobState::Stopped;
    older.runs[1].start_ms = None;
    for run in &mut older.runs {
        run.source = "Second".into();
        run.system = Some("macOS".into());
        run.machine_name = "Laptop".into();
        run.project = "motor-mount".into();
    }
    assert!(page.answered(&query, &report(json!(older))));
    assert_eq!(page.refresh(&state), Next::Draw);
    state.run_counts = None;
    let view = page.view(&state);
    assert_eq!(view.counts, before.counts);
    assert!(view.timeline.more.is_empty());
    assert_eq!(view.timeline.tracks.iter().map(|track| track.runs.len()).sum::<usize>(), 75);
    assert_eq!(view.schedule.lanes.iter().map(|lane| lane.clips.len()).collect::<Vec<_>>(), [60, 14]);
    assert!(view.projects.iter().any(|p| p.choice.name == "motor-mount"));
    state.run_counts = Some(counts);
    page.act(QueueIntent::Project { name: "motor-mount".into() }, &state);
    let project = page.view(&state);
    assert_eq!(project.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 13, 1, 1]);
    assert_eq!(project.timeline.title, "Run history · 15");
    assert_eq!(project.timeline.tracks.len(), 1);
    assert_eq!(project.finished.len(), 15);
    assert!(project.finished.iter().all(|row| {
        row.project == "motor-mount" && row.archive && row.system == Some(crate::shared::System::Mac) && !row.last_seen
    }));
    page.act(QueueIntent::Look { look: Look::Failed }, &state);
    page.act(QueueIntent::Find { text: "second fan".into() }, &state);
    let view = page.view(&state);
    let clips: Vec<_> = view.schedule.lanes.iter().flat_map(|lane| &lane.clips).collect();
    let [clip] = clips.as_slice() else { panic!() };
    assert_eq!(clip.look, Look::Failed);
    assert_eq!(clip.job, timeline::job_key(&older.runs[0]));
    assert!(clip.archive);
    let id = clip.job.clone();
    page.act(QueueIntent::ToggleFinished, &state);
    assert_eq!(page.act(QueueIntent::Open { id: id.clone() }, &state), Next::Draw);
    let selected = page.view(&state);
    assert!(!selected.collapsed);
    assert_eq!(value(preview(&selected), "Source"), Some("Second"));
    assert_eq!(value(preview(&selected), "Peak RAM"), Some("—"));
    assert!(selected.schedule.detail.contains("Second"));
    assert!(selected.selected.is_none());
    let [row] = selected.finished.as_slice() else { panic!() };
    assert!(row.archive && row.detail.is_some() && row.controls.buttons.is_empty());
    assert_eq!(row.priority, "Unknown");
    assert_eq!(row.priority_hue, 5);
    assert_eq!(page.act(command(&id, QueueCommand::Again), &state), Next::Draw);
    assert_eq!(page.act(QueueIntent::Files { job: id }, &state), Next::Draw);
}

#[test]
fn a_waiting_row_moves_to_the_chart_then_keeps_its_slot_and_actions_at_completion() {
    let mut state = Example::load().state;
    state.jobs.retain(|job| job.id == "J145");
    state.timeline = queue::Timeline::default();
    state.run_counts = None;
    let mut page = Memory::default();
    let id = "J145".to_owned();
    let job = &mut state.jobs[0];
    job.machine = Some("win".into());
    job.cores = Some(3);
    job.start = Some(state.now + 5.0);
    job.end = Some(state.now + 50.0);
    page.act(QueueIntent::Open { id: id.clone() }, &state);
    page.act(QueueIntent::TickAll { ticked: true }, &state);
    let waiting = page.view(&state);
    assert_eq!(value(preview(&waiting), "Request"), Some("CPU 12 · RAM Auto"));
    assert!(waiting.schedule.lanes.iter().all(|lane| lane.clips.is_empty()) && waiting.selected.is_none());
    assert_eq!(waiting.rows[0].look, Look::Waiting);
    assert_eq!(waiting.rows[0].started, "—");
    assert!(waiting.rows[0].progress.more.is_empty() && waiting.finish.is_empty());
    let priorities = waiting.rows[0].controls.fields.iter().find(|f| f.kind == QueueFieldKind::Priority).unwrap();
    assert_eq!(priorities.options.iter().map(|o| o.hue).collect::<Vec<_>>(), [Some(3), Some(2), Some(0), Some(5)]);
    assert_eq!(priorities.options.iter().find(|o| o.picked).unwrap().hue, Some(waiting.rows[0].priority_hue));
    assert_eq!(
        priorities.options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
        ["Cutoff", "High", "Mid", "Low"]
    );
    let Action::Set { change, .. } = action(page.act(edit(&id, QueueEdit::Cutoff), &state), false) else { panic!() };
    assert_eq!(change.priority, Some(queue::Priority::Cutoff));

    state.jobs[0].state = JobState::Running;
    state.jobs[0].start = Some(state.now - 0.125);
    let running = page.view(&state);
    assert_eq!(value(preview(&running), "Peak RAM"), Some("—"));
    assert!(running.rows.is_empty() && running.bulk.is_none());
    let clip = &running.schedule.lanes[0].clips[0];
    assert_eq!(clip.hue, waiting.rows[0].hue);
    assert_eq!(clip.hue, running.selected.as_ref().unwrap().hue);
    assert_eq!(clip.rows, 3);
    assert!(clip.picked && !clip.archive);
    let selected = running.selected.unwrap();
    assert_eq!(selected.id, id);
    assert_ne!(selected.started, "—");
    assert_eq!(selected.next_up, "—");
    assert_eq!(selected.controls.buttons[0].command, QueueCommand::Stop);
    assert_eq!(page.list(&state).rows[0].look, Look::Running);
    state.jobs[0].state = JobState::Done;
    state.jobs[0].ended_at = Some(state.now);
    let mut run = runs(1, 0).runs.remove(0);
    run.id.clone_from(&id);
    run.machine = "win".into();
    run.machine_name.clone_from(&state.machine("win").unwrap().name);
    run.start_ms = Some((state.jobs[0].start.unwrap() * 1000.0).round() as i64);
    run.end_ms = (state.now * 1000.0).round() as i64;
    run.cores = Some(3);
    state.timeline = queue::Timeline { runs: vec![run], total: 1 };
    state.now += 36000.0;
    let done = page.view(&state);
    assert_eq!(preview(&done).id, id);
    assert!(done.rows.is_empty());
    let [completed] = done.schedule.lanes[0].clips.as_slice() else { panic!() };
    assert_eq!((clip.top, clip.rows), (completed.top, completed.rows));
    assert_eq!(completed.look, Look::Done);
    assert_eq!(done.counts.iter().find(|c| c.look == Look::Done).unwrap().jobs, 1);
    assert!(done.selected.is_none());
    assert_eq!(done.finished[0].controls.buttons[0].command, QueueCommand::Again);
    assert!(
        matches!(action(page.act(command(&id, QueueCommand::Again), &state), false), Action::Again { jobs, .. } if jobs == [id.as_str()])
    );
    state.jobs.clear();
    let archived = page.view(&state);
    assert_eq!(preview(&archived).display_id, id);
    assert!(archived.selected.is_none());
    assert!(archived.schedule.lanes[0].clips[0].picked && archived.schedule.lanes[0].clips[0].archive);
}

#[test]
fn older_runs_keep_their_order_as_new_runs_finish_before_and_after_a_reply() {
    for watch_first in [true, false] {
        let mut state = State { timeline: runs(155, 0), ..State::default() };
        let mut page = Memory::default();
        let first = page.view(&state).timeline;
        assert_eq!(first.tracks[0].runs.len(), 60);
        assert!(!first.more.is_empty());
        let query = request(page.act(QueueIntent::OlderRuns, &state));
        assert_eq!(query, queue::Request::Timeline { offset: 60 }.into());
        assert_eq!(page.act(QueueIntent::OlderRuns, &state), Next::Draw);
        assert!(page.view(&state).timeline.more.is_empty());
        state.timeline = runs(157, 0);
        if watch_first {
            page.refresh(&state);
        }
        let reply = report(json!(runs(157, 60)));
        assert!(page.answered(&query, &reply));
        page.refresh(&state);
        assert!(page.answered(&query, &reply));
        assert_eq!(page.view(&state).timeline.tracks[0].runs.len(), 120);

        let query = request(page.act(QueueIntent::OlderRuns, &state));
        assert_eq!(query, queue::Request::Timeline { offset: 120 }.into());
        state.timeline = runs(158, 0);
        page.refresh(&state);
        assert!(page.answered(&query, &report(json!(runs(157, 120)))));
        let all = page.view(&state).timeline;
        assert_eq!(all.title, "Run history · 158");
        assert!(all.more.is_empty());
        assert_eq!(all.tracks[0].runs.len(), 158);
        for (n, card) in (1..=158).rev().zip(&all.tracks[0].runs) {
            assert_eq!(card.title, format!("J{n} · Fan cover"));
        }
        assert_eq!(page.act(QueueIntent::OlderRuns, &state), Next::Draw);
    }
}

#[test]
fn removed_computers_superseded_jobs_and_imports_survive_the_clock_and_list_filters() {
    let mut state = State { timeline: runs(4, 0), ..State::default() };
    let [local, imported, other, stopped] = state.timeline.runs.as_mut_slice() else { panic!() };
    imported.source = "Studio".into();
    imported.id = local.id.clone();
    imported.replay = false;
    imported.state = JobState::Failed;
    imported.cores = Some(8);
    imported.start_ms = Some(imported.end_ms - 65_000);
    other.source = "Lab".into();
    other.machine_name = "Laptop".into();
    stopped.machine.clear();
    stopped.machine_name = "Unassigned".into();
    stopped.cores = None;
    stopped.start_ms = None;
    stopped.state = JobState::Stopped;
    let mut page = Memory::default();
    let initial = page.view(&state).timeline;
    state.now = 2_000_000_000.0;
    page.act(QueueIntent::Find { text: "other".into() }, &state);
    page.act(QueueIntent::Span { minutes: 30 }, &state);
    page.act(QueueIntent::Look { look: Look::Waiting }, &state);
    let view = page.view(&state);
    assert!(
        view.rows.is_empty()
            && view.finished.is_empty()
            && view.schedule.lanes.iter().all(|lane| lane.clips.is_empty())
    );
    assert_eq!(view.timeline, initial);
    let [local, other, stopped] = initial.tracks.as_slice() else { panic!() };
    assert_ne!(local.id, other.id);
    assert_eq!(other.name, "Laptop");
    assert_ne!(local.runs[0].key, local.runs[1].key);
    assert_eq!(local.name, "Desktop");
    assert_eq!(local.runs[0].detail, "done · 1 core · Replay");
    assert_eq!(local.runs[0].time, format!("{} · 145 ms", words::stamp(1_700_000_004.0)));
    let failed = &local.runs[1];
    assert_eq!(failed.title, "J4 · Studio · Fan cover");
    assert_eq!(failed.look, Look::Failed);
    assert_eq!(failed.detail, "failed · 8 cores · COMSOL");
    for text in ["fan-noise", "Studio", "1 min 5 s", &words::stamp(1_699_999_938.0)] {
        assert!(failed.about.contains(text), "{}", failed.about);
    }
    assert_eq!(stopped.name, "Unassigned");
    assert!(stopped.runs[0].about.contains("Never started"));
    assert!(!stopped.runs[0].detail.contains("core"));
}

#[test]
fn renaming_a_computer_updates_older_local_runs_and_keeps_imported_names() {
    let mut state = Example::load().state;
    state.timeline = runs(63, 0);
    state.machines[0].id = "local".into();
    state.machines[0].name = "Desktop".into();
    let mut older = runs(63, 60);
    older.runs[1].machine = state.machines[1].id.clone();
    older.runs[1].machine_name = state.machines[1].name.clone();
    older.runs[2].source = "Studio".into();
    let mut page = Memory::default();
    let query = request(page.act(QueueIntent::OlderRuns, &state));
    assert!(page.answered(&query, &report(json!(older))));
    assert_eq!(page.view(&state).timeline.tracks.len(), 2);

    state.machines[0].name = "Tower".into();
    state.machines[1].name = "Laptop".into();
    state.timeline = runs(64, 0);
    for run in &mut state.timeline.runs {
        run.machine_name = "Tower".into();
    }
    page.refresh(&state);
    let renamed = page.view(&state).timeline;
    let [tower, laptop, imported] = renamed.tracks.as_slice() else { panic!() };
    assert_eq!(tower.name, "Tower");
    assert_eq!(tower.runs.len(), 62);
    assert!(tower.runs.last().unwrap().about.contains("Tower"));
    assert_eq!(laptop.name, "Laptop");
    assert!(laptop.runs[0].about.contains("Laptop"));
    assert_eq!(imported.name, "Desktop");
    assert!(imported.runs[0].about.contains("Studio"));
    state.machines.clear();
    assert_eq!(page.view(&state).timeline, renamed);
}

#[test]
fn an_older_import_resets_offsets_and_a_late_reply_cannot_bring_back_cleared_runs() {
    let mut state = State { timeline: runs(142, 0), ..State::default() };
    let mut page = Memory::default();
    let older = request(page.act(QueueIntent::OlderRuns, &state));
    assert!(!page.answered(&older, &Answer::refused("Offline.")));
    assert_eq!(request(page.act(QueueIntent::OlderRuns, &state)), older);
    assert!(page.answered(&older, &report(json!(runs(142, 60)))));
    state.timeline.total += 1;
    assert_eq!(request(page.act(QueueIntent::OlderRuns, &state)), older);
    state.timeline = queue::Timeline::default();
    page.refresh(&state);
    assert!(page.answered(&older, &report(json!(runs(142, 60)))));
    let history = page.view(&state).timeline;
    assert!(history.tracks.is_empty() && history.more.is_empty());
}

#[test]
fn desktop_shares_options_and_reuses_only_unchanged_lists() {
    let state = Example::load().state;
    let mut memory = Memory::default();
    let full = memory.view(&state);
    let mut desktop = memory.desktop(&state);
    let mut cache = Lists::default();
    cache.compact(&mut desktop);
    assert!(!desktop.reuse_lists);
    for (row, original) in desktop.rows.iter().zip(&full.rows) {
        if let Some(group) = row.controls.group {
            assert_eq!(desktop.choices[group as usize], original.controls.fields);
        } else {
            assert_eq!(row.controls.fields, original.controls.fields);
        }
    }
    let mut next = memory.desktop(&state);
    cache.compact(&mut next);
    assert!(next.reuse_lists && next.rows.is_empty());
    let mut changed = memory.desktop(&state);
    changed.rows[0].name.push('!');
    cache.compact(&mut changed);
    assert!(!changed.reuse_lists);
}

#[test]
fn live_readings_reuse_only_stable_rows_and_keep_the_full_schedule() {
    use comsolq_shared::updates::Pulse;
    let before = Example::load().state;
    let mut page = Memory::default();
    let mut cache = Lists::default();
    cache.compact(&mut page.desktop(&before));
    let mut now = before.clone();
    now.now += 2.0;
    now.machines[0].cpu_load = Some(crate::shared::Utilization { at_ms: (now.now * 1000.) as i64, percent: 42. });
    let pulse = Pulse::between(&before, &now).unwrap();
    assert!(cache.unchanged(&before, &pulse));
    let mut update = page.desktop_update(&now, Some(&cache));
    assert!(update.reuse_lists);
    update.reuse_lists = false;
    update.rows.clone_from(&cache.waiting);
    update.finished.clone_from(&cache.finished);
    update.choices.clone_from(&cache.choices);
    assert_eq!(update, page.desktop(&now));

    let mut changed = pulse.clone();
    changed.machines[0].core_limit += 1;
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse.clone();
    changed.now += 86400.;
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse.clone();
    changed.next = Some(Vec::new());
    assert!(!cache.unchanged(&before, &changed));
    changed = pulse;
    changed.jobs.push((0, before.jobs[0].clone()));
    assert!(!cache.unchanged(&before, &changed));
}
