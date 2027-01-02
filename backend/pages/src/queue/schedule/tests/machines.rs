#[test]
fn helpers_distinguish_a_manual_stop_from_an_unexpected_disconnect() {
    use crate::shared::HelperState;
    let mut state = Example::load().state;
    let mut page = Memory::default();
    assert!(view(&mut page, &state).lanes.iter().all(|lane| lane.settings.as_ref() == Some(&lane.id)));
    let remote = state.machines.iter().position(|m| m.address.is_some()).unwrap();
    state.machines[remote].online = false;
    let lost = view(&mut page, &state).lanes.remove(remote);
    assert!(lost.meters.is_empty());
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
    assert_eq!((lanes[0].plot_height, lanes[1].plot_height), (223, 141));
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
    assert_eq!((reset.lanes[0].plot_height, reset.lanes[1].plot_height), (141, 223));
}

#[test]
fn summary_uses_whole_machine_samples_and_folds_optional_readings_in_order() {
    use MeterKind::*;
    use crate::shared::{Commit as CommitSample, Pressure, Ram as RamSample, Utilization};
    let mut state = Example::load().state;
    let at_ms = milliseconds(state.now);
    let m = &mut state.machines[0];
    m.cores = 24;
    m.core_limit = 16;
    m.cpu_load = Some(Utilization { at_ms, percent: 56. });
    m.gpu_load = Some(Utilization { at_ms, percent: 90. });
    m.ram = Some(RamSample { at_ms, used_mb: 30 * 1024, total_mb: 64 * 1024, pressure: Pressure::Hold });
    m.commit = Some(CommitSample { at_ms, free_mb: 1024, limit_mb: 32768, pressure: Pressure::Freeze });
    m.disk_keep = 20;
    m.disk_total = 100.;
    m.disk = 9.;
    let mut page = Memory::default();
    let lanes = view(&mut page, &state).lanes;
    let meters = &lanes[0].meters;
    assert_eq!(
        meters.iter().map(|m| (m.kind, m.min_height)).collect::<Vec<_>>(),
        [(Cpu, 59), (Ram, 100), (Disk, 141), (Gpu, 182), (Commit, 223)]
    );
    assert_eq!(meters[0].label, "CPU 56%");
    assert_eq!(meters[0].value, "13.4 / 24 cores");
    assert_eq!(meters[1].value, "30.0 / 64 GB");
    assert_eq!(
        meters.iter().map(|m| m.pressure.text.as_str()).collect::<Vec<_>>(),
        ["Normal", "High", "High", "High", "Very high"]
    );
    assert!((meters[2].fill - 0.91).abs() < 1e-6);
    assert_eq!(meters[4].fill, 31. / 32.);
    assert_eq!(lanes[1].meters.iter().map(|m| m.kind).collect::<Vec<_>>(), [Cpu, Ram, Disk]);
    state.machines[0].gpu = None;
    state.machines[0].disk = 20.;
    state.now += 16.;
    let stale = view(&mut page, &state).lanes.remove(0).meters;
    assert_eq!(stale[3].min_height, 182);
    assert_eq!(stale[0].value, "— / 24 cores");
    assert_eq!(stale[2].pressure.text, "Normal");
    for i in [0, 1, 3] {
        assert_eq!(stale[i].pressure.text, "—");
        assert_eq!(stale[i].fill, 0.);
    }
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
