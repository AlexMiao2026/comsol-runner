#[test]
fn zoom_keeps_the_pointer_time_and_restores_all_tracks_and_slots() {
    let mut second = record("J3", 21_000, 31_000, 3);
    second.machine = "mac".into();
    second.machine_name = "Laptop".into();
    let state = history(vec![record("J1", 1_000, 81_000, 1), record("J2", 21_000, 21_000, 2), second]);
    let mut page = Memory::default();
    let all = page.view(&state);
    assert!(all.schedule.can_zoom_in && !all.schedule.can_zoom_out);
    let at = all.schedule.lanes[0].clips[1].left;
    assert_eq!(at, 0.25);
    for invalid in [f64::NAN, -0.01, 1.1] {
        page.act(QueueIntent::Zoom { at: invalid, inward: true }, &state);
        assert_eq!(page.view(&state).schedule, all.schedule);
    }
    page.act(QueueIntent::Zoom { at, inward: true }, &state);
    let zoom = page.view(&state).schedule;
    assert!(zoom.can_zoom_in && zoom.can_zoom_out && zoom.earlier && zoom.later);
    assert_eq!(zoom.zoom_at, 0.5);
    assert_eq!(zoom.lanes[0].clips[1].left, at);
    assert_eq!(zoom.lanes[1].clips[0].left, at);
    assert_eq!(zoom.lanes[1].clips[0].width, 0.25);
    assert_eq!(bands(&zoom, "0:J2"), bands(&all.schedule, "0:J2"));
    page.act(QueueIntent::Zoom { at, inward: false }, &state);
    assert_eq!(page.view(&state), all);
}

#[test]
fn zoom_buttons_follow_live_and_can_return_to_a_span_wider_than_the_history() {
    let mut state = Example::load().state;
    state.jobs.truncate(1);
    state.timeline = Timeline::default();
    let job = &mut state.jobs[0];
    job.state = JobState::Running;
    job.machine = Some(state.machines[0].id.clone());
    job.cores = Some(1);
    job.start = Some(state.now);
    let mut page = Memory::default();
    let point = page.view(&state).schedule;
    assert!(!point.can_zoom_in && !point.can_zoom_out);
    assert_eq!(point.lanes[0].clips[0].width, 0.);
    page.act(QueueIntent::Span { minutes: 5 }, &state);
    let live = page.view(&state).schedule;
    assert!(live.can_zoom_in && !live.can_zoom_out);
    page.act(QueueIntent::Zoom { at: live.zoom_at, inward: true }, &state);
    state.now += 10.;
    let zoom = page.view(&state).schedule;
    assert!(zoom.show_now && zoom.can_zoom_out);
    assert_eq!(zoom.now, live.now);
    assert!((zoom.lanes[0].clips[0].width - 10. / 150.).abs() < 1e-10);
    page.act(QueueIntent::Zoom { at: zoom.zoom_at, inward: false }, &state);
    let restored = page.view(&state).schedule;
    page.act(QueueIntent::Live, &state);
    assert_eq!(page.view(&state).schedule, restored);
    for _ in 0..20 {
        let schedule = page.view(&state).schedule;
        page.act(QueueIntent::Zoom { at: schedule.zoom_at, inward: true }, &state);
    }
    let smallest = page.view(&state).schedule;
    assert!(!smallest.can_zoom_in && smallest.can_zoom_out);
    assert_eq!(smallest.lanes[0].clips[0].width, 1.0);
}
