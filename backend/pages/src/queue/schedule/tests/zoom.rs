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
fn wheel_follows_live_and_can_return_to_a_span_wider_than_the_history() {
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
    page.act(QueueIntent::Wheel { at: 0.1, inward: true }, &state);
    state.now += 10.;
    let zoom = page.view(&state).schedule;
    assert!(zoom.live && zoom.show_now && zoom.can_zoom_out);
    assert_eq!(zoom.now, live.now);
    assert!((zoom.lanes[0].clips[0].width - 10. / 150.).abs() < 1e-10);
    page.act(QueueIntent::Wheel { at: 0.7, inward: false }, &state);
    let restored = page.view(&state).schedule;
    page.act(QueueIntent::Live, &state);
    assert_eq!(page.view(&state).schedule, restored);
    for _ in 0..20 {
        page.act(QueueIntent::Wheel { at: 0.5, inward: true }, &state);
    }
    let smallest = page.view(&state).schedule;
    assert!(!smallest.can_zoom_in && smallest.can_zoom_out);
    assert_eq!(smallest.lanes[0].clips[0].width, 1.0);
}

#[test]
fn dragging_keeps_the_grabbed_time_and_returns_to_live_even_after_a_tick() {
    let mut state = history(vec![record("J1", 0, 600_000, 1)]);
    let mut page = Memory::default();
    page.axis.span(4);
    view(&mut page, &state);
    for at in [0.0, 0.5, 0.99] {
        page.act(QueueIntent::Wheel { at, inward: true }, &state);
        assert!(view(&mut page, &state).live);
    }
    let drag = |start, offset| QueueIntent::DragTimeline { start, offset };
    page.act(drag(Some(0.3), 0.2), &state);
    let past = view(&mut page, &state);
    assert!(!past.live && !past.show_now && past.later);
    assert_eq!(past.range, axis::range(BASE + 564_000, BASE + 594_000, true));
    state.now += 3.0;
    page.act(drag(None, 0.4), &state);
    assert_eq!(view(&mut page, &state).range, axis::range(BASE + 558_000, BASE + 588_000, true));
    page.act(drag(None, 0.0), &state);
    assert!(view(&mut page, &state).live);
    page.act(drag(Some(0.2), 0.5), &state);
    view(&mut page, &state);
    page.act(QueueIntent::Wheel { at: 0.25, inward: true }, &state);
    let zoomed = view(&mut page, &state);
    assert_eq!(zoomed.range, axis::range(BASE + 561_750, BASE + 576_750, true));
    page.act(drag(Some(0.8), -2.0), &state);
    assert!(view(&mut page, &state).live);
    state.now += 2.0;
    let latest = view(&mut page, &state);
    assert_eq!(latest.range, axis::range(BASE + 590_000, BASE + 605_000, true));
    page.act(drag(Some(0.2), 0.5), &state);
    assert!(!view(&mut page, &state).live);
    page.act(QueueIntent::Live, &state);
    assert_eq!(view(&mut page, &state), latest);
}

#[test]
fn dragging_a_compressed_gap_back_to_the_last_pixel_resumes_following() {
    let state = history(vec![record("J1", 0, 600_000, 1), record("J2", 7_800_000, 8_400_000, 1)]);
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    page.axis.width(1000.0);
    page.axis.span(15);
    let live = view(&mut page, &state);
    let at = live.gaps[0].left + live.gaps[0].width / 2.0;
    page.act(QueueIntent::DragTimeline { start: Some(at), offset: 0.2 }, &state);
    let past = view(&mut page, &state);
    assert!(!past.live);
    assert!((past.gaps[0].left - live.gaps[0].left - 0.2).abs() < 1e-8);
    page.act(QueueIntent::DragTimeline { start: Some(at + 0.2), offset: -0.1995 }, &state);
    assert_eq!(view(&mut page, &state), live);
}
