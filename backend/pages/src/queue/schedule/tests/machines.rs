#[test]
fn helpers_distinguish_a_manual_stop_from_an_unexpected_disconnect() {
    use crate::shared::HelperState;
    let mut state = Example::load().state;
    let mut page = Memory::default();
    assert!(view(&mut page, &state).lanes.iter().all(|lane| lane.settings.as_ref() == Some(&lane.id)));
    let remote = state.machines.iter().position(|m| m.address.is_some()).unwrap();
    state.machines[remote].online = false;
    let lost = view(&mut page, &state).lanes.remove(remote);
    assert_eq!(lost.settings.as_ref(), Some(&lost.id));
    assert_eq!(lost.ram.percent, "—");
    assert_eq!(lost.closed_tone, Tone::Warn);
    assert!(lost.closed.starts_with("No connection"));
    state.machines[remote].helper = Some(HelperState::Stopped);
    let stopped = view(&mut page, &state).lanes.remove(remote);
    assert_eq!(stopped.closed_tone, Tone::Plain);
    assert_eq!(stopped.closed, "Helper stopped");
    let machine = stopped.settings.unwrap();
    let intent = QueueIntent::OpenSettings { machine: machine.clone() };
    assert_eq!(page.act(intent.clone(), &state), Next::Show(crate::PageName::Settings, machine));
    state.via_helper = true;
    let forwarded = view(&mut page, &state);
    assert!(forwarded.lanes.iter().all(|lane| lane.settings.is_none()));
    assert_eq!(page.act(intent, &state), Next::Draw);
    assert_eq!(forwarded.lanes[remote].closed, stopped.closed);
}

#[test]
fn archive_only_history_has_a_compact_time_range_and_no_helper_controls() {
    let state = history(vec![record("J1", 0, 120_000, 2)]);
    let schedule = view(&mut Memory::default(), &state);
    assert!(schedule.lanes[0].settings.is_none());
    let from = words::clock(BASE as f64 / 1000.0);
    assert_eq!(schedule.short_range, format!("{from} – {}", words::clock(state.now)));
}

#[test]
fn resizing_follows_computer_ids_without_moving_jobs_or_changing_time() {
    let mut state = Example::load().state;
    state.machines[0].core_limit = 16;
    let mut page = Memory::default();
    let mut expected = page.view(&state);
    let lanes = &mut expected.schedule.lanes;
    assert_eq!((lanes[0].plot_height, lanes[1].plot_height), (136, 104));
    let resize = |machine: &str, pixels| QueueIntent::ResizeLanes {
        heights: vec![LaneHeight { machine: machine.into(), pixels }],
    };
    assert_eq!(page.act(resize(&lanes[0].id, 114), &state), Next::Draw);
    assert_eq!(page.act(resize(&lanes[1].id, 132), &state), Next::Draw);
    lanes[0].plot_height = 114;
    lanes[1].plot_height = 132;
    assert_eq!(page.view(&state), expected);
    state.machines[0].core_limit = 24;
    state.machines.swap(0, 1);
    let changed = view(&mut page, &state);
    assert_eq!((changed.lanes[0].plot_height, changed.lanes[1].plot_height), (132, 130));
    state.machines[1].core_limit = 16;
    assert_eq!(view(&mut page, &state).lanes[1].plot_height, 114);
    page.act(QueueIntent::ResizeLanes { heights: vec![] }, &state);
    let reset = view(&mut page, &state);
    assert_eq!((reset.lanes[0].plot_height, reset.lanes[1].plot_height), (104, 136));
}

#[test]
fn job_hues_follow_numbers_across_attempts_and_views_even_in_one_project() {
    let mut stopped = record("J17", 100, 300, 1);
    stopped.source = "Attempt 1".into();
    stopped.state = JobState::Stopped;
    let state = history(vec![
        record("J1", 0, 50, 1),
        record("J2", 50, 100, 1),
        stopped,
        record("J17", 300, 400, 1),
        record("J18.1", 400, 500, 1),
        record("J18.2", 500, 600, 1),
    ]);
    let mut page = Memory::default();
    let all = page.view(&state);
    let clips = &all.schedule.lanes[0].clips;
    assert_eq!(clips.iter().map(|c| c.hue).collect::<Vec<_>>(), [0, 1, 1, 1, 2, 3]);
    for clip in clips {
        assert_eq!(all.finished.iter().find(|r| r.id == clip.job).unwrap().hue, clip.hue);
        assert_eq!(all.timeline.tracks[0].runs.iter().find(|r| r.key == clip.job).unwrap().hue, clip.hue);
    }
    page.act(QueueIntent::Project { name: "fan-noise".into() }, &state);
    page.act(QueueIntent::Look { look: Look::Stopped }, &state);
    page.act(QueueIntent::TimelineLook { look: Look::Stopped }, &state);
    let filtered = page.view(&state);
    assert_eq!(filtered.schedule.lanes[0].clips, [clips[2].clone()]);
    assert_eq!(filtered.finished.len(), 1);
}
