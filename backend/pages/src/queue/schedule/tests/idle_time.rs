#[test]
fn pan_and_focus_can_reach_a_subsecond_run_in_an_idle_multi_hour_history() {
    let state = history(vec![record("J1", 0, 200, 1), record("J2", 10_000_000, 10_000_005, 1)]);
    let mut page = Memory::default();
    let mut schedule = view(&mut page, &state);
    assert_eq!(schedule.lanes[0].clips.len(), 2);
    assert!(schedule.marks.iter().filter(|m| !m.text.is_empty()).count() > 3);
    page.axis.span(120);
    schedule = view(&mut page, &state);
    assert!(schedule.earlier && !schedule.later && schedule.show_now);
    page.axis.pan(false);
    schedule = view(&mut page, &state);
    assert!(!schedule.earlier && schedule.later);
    for _ in 0..8 {
        let clip = &schedule.lanes[0].clips[0];
        assert_eq!(clip.job, "0:J1");
        page.axis.focus(clip.left + clip.width / 2.0);
        schedule = view(&mut page, &state);
    }
    assert!(schedule.lanes[0].clips[0].width > 0.8);
    assert!(schedule.range.contains('.'));
    page.axis.live();
    let latest = view(&mut page, &state);
    assert_eq!(latest.lanes[0].clips[0].job, "0:J2");
    assert!(latest.live && latest.show_now && !latest.later);
}

#[test]
fn compress_global_idle_between_runs_and_through_now_even_when_a_machine_is_filtered_out() {
    let mut other = record("J2", 100_000, 360_000, 2);
    other.machine = "mac".into();
    other.machine_name = "Laptop".into();
    let mut state = history(vec![
        record("J1", 0, 300_000, 1),
        other,
        record("J3", 582_000, 882_000, 1),
        record("J4", 1_001_000, 1_301_000, 1),
    ]);
    state.now += 230.0;
    let mut page = Memory::default();
    let initial = page.view(&state).schedule;
    assert!(initial.gaps.is_empty() && !initial.compress_idle);
    page.act(QueueIntent::CompressIdle { enabled: true }, &state);
    let all = page.view(&state).schedule;
    assert!(all.compress_idle && all.show_now);
    let [first, middle, last] = all.gaps.as_slice() else { panic!() };
    assert_eq!(first.label, "// 3 min 42 s");
    assert_eq!(middle.label, "// 1 min 59 s");
    assert_eq!(last.label, "// 3 min 50 s");
    // 960 busy seconds across both computers plus three 16-second bands.
    assert_eq!(first.left, 360.0 / 1008.0);
    assert_eq!(all.lanes[0].clips[1].left, first.left + first.width);
    assert_eq!(last.left + last.width, 1.0);
    for gap in &all.gaps {
        assert!((gap.width - 16.0 / 1008.0).abs() < 1e-9);
        assert!(all.marks.iter().all(|m| m.at < gap.left || m.at > gap.left + gap.width));
    }
    assert_eq!(all.range, initial.range);
    page.act(QueueIntent::TimelineFind { text: "J3".into() }, &state);
    let filtered = page.view(&state).schedule;
    assert_eq!(all.gaps, filtered.gaps);
    assert_eq!(filtered.lanes[0].clips, [all.lanes[0].clips[1].clone()]);
    assert!(filtered.lanes[1].clips.is_empty());
    page.act(QueueIntent::TimelineFind { text: String::new() }, &state);
    page.act(QueueIntent::CompressIdle { enabled: false }, &state);
    assert_eq!(page.view(&state).schedule, initial);
}

#[test]
fn many_gaps_share_a_fifth_of_the_chart_without_expanding_short_handoffs() {
    let mut runs = Vec::new();
    let mut start = 0;
    for i in 0..124 {
        runs.push(record(&format!("J{i}"), start, start + 1000, 1));
        start += 1000 + if i == 0 { 1 } else { 222_000 };
    }
    let mut state = history(runs);
    state.now += 21_600.0;
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    let all = view(&mut page, &state);
    assert!(!all.earlier && !all.later && all.show_now);
    let clips = &all.lanes[0].clips;
    assert_eq!(clips.len(), 124);
    assert_eq!(all.gaps.len(), 123);
    let short = clips[1].left - clips[0].width;
    assert!((short - 1.0 / 155_000.0).abs() < 1e-12);
    assert!((all.gaps.iter().map(|gap| gap.width).sum::<f64>() + short - 0.2).abs() < 1e-12);
    assert!(clips.iter().all(|clip| (clip.width - 1.0 / 155.0).abs() < 1e-12));
}

#[test]
fn an_instant_at_now_stays_on_the_edge_after_fractional_bands() {
    let mut runs: Vec<_> = (0..7).map(|i| record(&format!("J{i}"), i * 1000, i * 1000 + 100, 1)).collect();
    runs.push(record("J7", 7000, 7000, 1));
    let state = history(runs);
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    let all = view(&mut page, &state);
    let clips = &all.lanes[0].clips;
    assert_eq!(clips.len(), 8);
    assert_eq!((clips[7].left, clips[7].width), (1.0, 0.0));
}

#[test]
fn detached_history_keeps_its_end_as_the_clock_moves() {
    let mut state = history(vec![record("J1", 0, 600_000, 1)]);
    state.now += 10_800.0;
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    page.axis.span(1);
    let live = view(&mut page, &state);
    assert!(live.show_now && live.live);
    assert_eq!(live.range, axis::range(BASE + 541_000, BASE + 11_400_000, false));
    page.axis.pan(false);
    let past = view(&mut page, &state);
    assert!(!past.show_now && !past.live);
    assert_eq!(past.range, axis::range(BASE + 511_000, BASE + 571_000, false));
    state.now += 10.0;
    let later = view(&mut page, &state);
    assert_eq!(later.range, past.range);
    assert_eq!(later.marks, past.marks);
    assert_eq!(later.clock, format!("Now {}", &words::stamp(state.now)[11..]));
    page.axis.pan(true);
    let edge = view(&mut page, &state);
    assert!(edge.show_now && !edge.live && !edge.later);
    assert!(edge.marks.iter().all(|mark| mark.gone));
}

#[test]
fn instant_only_history_has_a_finite_scale_and_a_fractional_fit_needs_one_zoom_out() {
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    let points = history(vec![record("J1", 0, 0, 1), record("J2", 10_000, 10_000, 1)]);
    let instants = view(&mut page, &points);
    assert!(!instants.can_zoom_in && !instants.can_zoom_out);
    assert_eq!(instants.lanes[0].clips.len(), 2);
    assert!(instants.gaps[0].width > 0.0 && instants.gaps[0].width < 0.02);

    let mut state = history(vec![record("J1", 0, 99, 1)]);
    state.now += 1200.0;
    let all = view(&mut page, &state);
    // A fitted 100.65 ms rounds to 50 ms on zoom in.
    page.axis.zoom(1.0, true);
    assert!(view(&mut page, &state).can_zoom_out);
    page.axis.zoom(1.0, false);
    assert_eq!(view(&mut page, &state), all);
}

#[test]
fn only_gaps_wider_than_a_band_fold_and_the_band_tracks_the_zoom() {
    let state = history(vec![record("J1", 0, 30_000, 1), record("J2", 31_000, 70_000, 1)]);
    let mut page = Memory::default();
    page.axis.compress_idle = true;
    page.axis.width(600.0);
    let all = view(&mut page, &state);
    assert!(all.gaps.is_empty());
    assert_eq!(all.lanes[0].clips[1].left, 31.0 / 70.0);
    page.axis.zoom(0.45, true);
    let zoom = view(&mut page, &state);
    assert!((zoom.gaps[0].width - 0.025).abs() < 1e-12);
    page.axis.width(2000.0);
    let wider = view(&mut page, &state);
    assert!((wider.gaps[0].width - 0.01).abs() < 1e-12);
    assert!((wider.lanes[0].clips[1].left - 0.45 + 500.0 / 35_000.0).abs() < 1e-12);
}

#[test]
fn zoom_focus_and_pan_restore_real_time_inside_a_compressed_gap() {
    let state = history(vec![record("J1", 0, 600_000, 1), record("J2", 7_800_000, 8_400_000, 1)]);
    let mut page = Memory::default();
    page.axis.width(1000.0);
    page.act(QueueIntent::CompressIdle { enabled: true }, &state);
    let all = view(&mut page, &state);
    let at = all.gaps[0].left + all.gaps[0].width / 4.0;
    page.axis.zoom(at, true);
    let zoom = view(&mut page, &state);
    let gap = &zoom.gaps[0];
    assert!((gap.width - 0.02).abs() < 1e-9);
    assert!((gap.left + gap.width / 4.0 - at).abs() < 1e-9);
    page.axis.focus(at);
    let focused = view(&mut page, &state);
    assert!(!focused.live && !focused.show_now && focused.clock == all.clock);
    let end = focused.marks.last().unwrap();
    assert_eq!(end.at, 1.0);
    assert!(!end.gone && focused.range.ends_with(&end.text));
    assert!(focused.marks.iter().filter(|m| m.gone).all(|m| m.at < 0.84));
    let gap = &focused.gaps[0];
    assert!((gap.left + gap.width / 4.0 - 0.5).abs() < 1e-9);
    page.axis.pan(false);
    let earlier = view(&mut page, &state);
    assert!((earlier.gaps[0].left - gap.left - 0.5).abs() < 1e-5);
    page.axis.pan(true);
    let back = view(&mut page, &state);
    assert!((back.gaps[0].left - gap.left).abs() < 1e-5);
    page.act(QueueIntent::CompressIdle { enabled: false }, &state);
    let linear = view(&mut page, &state);
    assert_eq!(linear.range, axis::range(BASE + 2_323_500, BASE + 2_476_500, false));
    page.act(QueueIntent::Live, &state);
    let live = view(&mut page, &state);
    assert!(live.show_now && live.live);
    assert_eq!(live.range, axis::range(BASE + 8_247_000, BASE + 8_400_000, false));
}

#[test]
fn millisecond_zoom_skips_a_day_of_idle_ticks_and_can_zoom_back_to_all() {
    let mut state = history(vec![record("J1", 0, 100, 1)]);
    state.now += 86_400.0;
    let mut page = Memory::default();
    page.act(QueueIntent::CompressIdle { enabled: true }, &state);
    let all = view(&mut page, &state);
    assert!(all.lanes[0].clips[0].width > 0.98);
    page.axis.span(60);
    page.axis.pan(false);
    assert_eq!(view(&mut page, &state), all);
    page.axis.zoom(1.0, true);
    let closer = view(&mut page, &state);
    assert!(closer.earlier && closer.live && !closer.later);
    page.axis.zoom(1.0, false);
    assert_eq!(view(&mut page, &state), all);
    let mut schedule = all.clone();
    for _ in 0..20 {
        page.axis.zoom(schedule.zoom_at, true);
        schedule = view(&mut page, &state);
    }
    assert!(!schedule.can_zoom_in && schedule.can_zoom_out);
    assert!(schedule.show_now && schedule.marks.len() <= 10);
    let [gap] = schedule.gaps.as_slice() else { panic!() };
    assert!((gap.width - 20.0 / 1200.0).abs() < 1e-9);
    assert_eq!(gap.left + gap.width, 1.0);
    for _ in 0..20 {
        page.axis.zoom(schedule.zoom_at, false);
        schedule = view(&mut page, &state);
    }
    assert_eq!(schedule, all);
}
