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
