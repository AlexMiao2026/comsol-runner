use super::*;
use crate::example::Example;
use crate::queue::{LaneHeight, QueueIntent};
use crate::shared::Next;
use comsolq_shared::queue::{JobState, Timeline};

const BASE: i64 = 1_700_000_000_000;

fn view(page: &mut Memory, state: &State) -> Schedule {
    page.view(state).schedule
}

fn record(id: &str, start: i64, end: i64, cores: u32) -> RunRecord {
    RunRecord {
        id: id.into(),
        name: "Fan cover".into(),
        project: "fan-noise".into(),
        source: String::new(),
        machine: "win".into(),
        machine_name: "Desktop".into(),
        machine_cores: None,
        system: Some("Windows".into()),
        priority: None,
        cores: Some(cores),
        start_ms: Some(BASE + start),
        end_ms: BASE + end,
        state: JobState::Done,
        replay: true,
    }
}

fn history(runs: Vec<RunRecord>) -> State {
    State {
        now: runs.iter().map(|r| r.end_ms).max().unwrap_or(BASE) as f64 / 1000.0,
        timeline: Timeline { total: runs.len() as u64, runs },
        ..State::default()
    }
}

fn bands(schedule: &Schedule, id: &str) -> Vec<(u32, u32)> {
    schedule.lanes.iter().flat_map(|lane| &lane.clips).filter(|c| c.job == id).map(|c| (c.top, c.rows)).collect()
}

#[test]
fn helpers_distinguish_a_manual_stop_from_an_unexpected_disconnect() {
    use crate::shared::HelperState;
    let mut state = Example::load().state;
    let mut page = Memory::default();
    assert!(view(&mut page, &state).lanes.iter().all(|lane| lane.settings.is_none()));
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
    assert_eq!((lanes[0].plot_height, lanes[1].plot_height), (96, 80));
    let resize = |machine: &str, pixels| QueueIntent::ResizeLanes {
        heights: vec![LaneHeight { machine: machine.into(), pixels }],
    };
    assert_eq!(page.act(resize(&lanes[0].id, 74), &state), Next::Draw);
    assert_eq!(page.act(resize(&lanes[1].id, 132), &state), Next::Draw);
    lanes[0].plot_height = 74;
    lanes[1].plot_height = 132;
    assert_eq!(page.view(&state), expected);
    state.machines[0].core_limit = 24;
    state.machines.swap(0, 1);
    let changed = view(&mut page, &state);
    assert_eq!((changed.lanes[0].plot_height, changed.lanes[1].plot_height), (132, 96));
    state.machines[1].core_limit = 16;
    assert_eq!(view(&mut page, &state).lanes[1].plot_height, 74);
    page.act(QueueIntent::ResizeLanes { heights: vec![] }, &state);
    let reset = view(&mut page, &state);
    assert_eq!((reset.lanes[0].plot_height, reset.lanes[1].plot_height), (80, 96));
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
    let filtered = page.view(&state);
    assert_eq!(filtered.schedule.lanes[0].clips, [clips[2].clone()]);
    assert_eq!(filtered.finished.len(), 1);
}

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

#[test]
fn milliseconds_and_archive_keys_are_shared_across_tracks() {
    let first = record("J1", 1, 207, 3);
    let mut other = first.clone();
    other.source = "Other".into();
    other.machine_name = "Laptop".into();
    other.system = Some("macOS".into());
    other.machine_cores = Some(12);
    other.replay = false;
    let key = timeline::job_key(&other);
    let mut no_start = record("J3", 0, 205, 1);
    no_start.start_ms = None;
    no_start.cores = None;
    no_start.state = JobState::Stopped;
    let mut stopped = record("J2", 206, 208, 4);
    stopped.state = JobState::Stopped;
    let state = history(vec![first.clone(), first, other, stopped, no_start, record("J4", 208, 209, 4)]);
    let mut page = Memory::default();
    let all = page.view(&state).schedule;
    assert!(all.show_now && all.clock.starts_with("Now ") && !all.earlier && !all.later);
    assert_eq!(all.lanes.len(), 2);
    let desktop = &all.lanes[0];
    let laptop = &all.lanes[1];
    assert_eq!((desktop.rows, laptop.rows), (7, 12));
    assert_eq!(laptop.system, System::Mac);
    assert_eq!((desktop.clips.len(), laptop.clips.len()), (3, 1));
    let a = &desktop.clips[0];
    let b = &laptop.clips[0];
    assert_eq!((a.left, a.width), (b.left, b.width));
    assert!(a.width > 0.8 && a.archive && b.archive && a.job != b.job);
    assert_eq!(desktop.clips[1].top, 3, "even one overlapping millisecond needs its own slots");
    assert_eq!(desktop.clips[2].top, 0, "an exact handoff can reuse slots");
    assert!(all.marks.iter().any(|m| m.text.contains('.')));
    assert_eq!(page.act(QueueIntent::Open { id: key }, &state), Next::Draw);
    let selected = page.view(&state).schedule;
    assert!(selected.lanes[1].clips[0].picked && !selected.lanes[0].clips[0].picked);
    for part in ["Other", "COMSOL", "206 ms", "Slots 1–3", ".001", ".207"] {
        assert!(selected.detail.contains(part), "{}", selected.detail);
    }
}

#[test]
fn split_runs_keep_every_slot_through_filtering_and_loading_an_older_page() {
    let mut state =
        history(vec![record("J1", 0, 10, 2), record("J2", 1, 40, 2), record("J3", 2, 10, 2), record("J4", 10, 20, 4)]);
    let mut page = Memory::default();
    let split = [(0, 2), (4, 2)];
    let all = view(&mut page, &state);
    assert_eq!(all.lanes[0].rows, 6);
    assert_eq!(bands(&all, "0:J4"), split);
    assert!(all.lanes[0].clips.last().unwrap().about.contains("Slots 1–2, 5–6"));
    page.act(QueueIntent::Find { text: "J4".into() }, &state);
    let filtered = view(&mut page, &state);
    assert_eq!(filtered.lanes[0].clips.len(), 2);
    assert_eq!(bands(&filtered, "0:J4"), split);
    page.act(QueueIntent::Find { text: String::new() }, &state);
    state.timeline.runs.push(record("J5", -5, 15, 3));
    state.timeline.total += 1;
    let more = view(&mut page, &state);
    assert_eq!(bands(&more, "0:J4"), split);
    assert_eq!(bands(&more, "0:J5"), [(6, 3)]);
    assert_eq!(more.lanes[0].rows, 9);
}

#[test]
fn only_the_display_is_cropped_when_a_limit_changes() {
    let mut state = Example::load().state;
    state.jobs.clear();
    state.machines.truncate(1);
    let mut first = record("J1", 0, 50, 15);
    first.machine_cores = Some(64);
    let past = history(vec![first, record("J2", 1, 80, 4), record("J3", 2, 100, 15)]);
    state.timeline = past.timeline;
    state.now = past.now;
    let mut page = Memory::default();
    let full = page.view(&state);
    assert_eq!(full.schedule.lanes[0].rows, 24);
    assert_eq!(bands(&full.schedule, "0:J3"), [(19, 5)]);
    state.machines[0].core_limit = 16;
    let limited = page.view(&state);
    let lane = &limited.schedule.lanes[0];
    assert_eq!(lane.rows, 16);
    assert_eq!(lane.slots.last().unwrap().text, "16");
    assert_eq!((lane.plot_height, lane.min_height), (96, 64));
    assert_eq!((full.schedule.lanes[0].plot_height, full.schedule.lanes[0].min_height), (144, 96));
    assert_eq!(bands(&limited.schedule, "0:J2"), [(15, 1)]);
    assert!(bands(&limited.schedule, "0:J3").is_empty());
    assert_eq!(lane.clips[1].names.last().unwrap(), "J2");
    assert!(lane.clips[1].about.contains("Slots 16–19"));
    assert_eq!(limited.schedule.range, full.schedule.range);
    assert_eq!(limited.timeline, full.timeline);
    assert_eq!(limited.finished, full.finished);
    state.machines[0].core_limit = 24;
    assert_eq!(page.view(&state), full);
}

#[test]
fn an_offline_job_stops_at_its_last_report_and_becomes_live_again_in_place() {
    let mut state = Example::load().state;
    let remote = state.machines.iter().position(|m| m.address.is_some()).unwrap();
    let machine = state.machines[remote].id.clone();
    state.jobs.retain(|job| job.machine.as_ref() == Some(&machine) && job.is_active());
    state.jobs.truncate(1);
    state.timeline = Timeline::default();
    let job = &mut state.jobs[0];
    job.start = Some(state.now - 120.);
    job.percent = 61;
    let id = job.id.clone();
    let mut page = Memory::default();
    page.act(QueueIntent::Open { id: id.clone() }, &state);
    let connected = page.view(&state);
    assert_eq!(connected.counts[0].jobs, 1);
    assert_eq!(connected.schedule.lanes[remote].progress.len(), 1);
    state.machines[remote].online = false;
    state.machines[remote].last_seen = state.now;
    state.now += 60.;
    let offline = page.view(&state);
    assert_eq!(offline.counts[0].jobs, 0);
    let row = &offline.active[0];
    assert_eq!(row.status, "Last seen");
    assert!(row.last_seen);
    assert_eq!(row.system, Some(System::Mac));
    assert_eq!(row.progress.percent, "61%");
    assert_eq!(row.elapsed, connected.active[0].elapsed);
    assert!(row.preview.iter().any(|fact| fact.name == "Last seen"));
    let lane = &offline.schedule.lanes[remote];
    assert_eq!(lane.resources.cpu, "—");
    assert!(lane.progress.is_empty());
    let clip = &lane.clips[0];
    assert!((clip.left + clip.width - 2. / 3.).abs() < 1e-8);
    assert!(clip.about.contains("Last seen") && clip.about.contains("61%"));
    page.act(QueueIntent::Look { look: Look::Running }, &state);
    let filtered = page.view(&state);
    assert!(filtered.active.is_empty() && filtered.schedule.lanes[remote].clips.is_empty());
    state.machines[remote].online = true;
    let restored = page.view(&state);
    assert_eq!(restored.active[0].status, "Running");
    assert!(!restored.active[0].last_seen);
    assert_eq!(restored.counts[0].jobs, 1);
    assert_eq!(bands(&restored.schedule, &id), bands(&connected.schedule, &id));
    assert_eq!(restored.schedule.lanes[remote].progress.len(), 1);
    assert!(restored.schedule.lanes[remote].settings.is_none());
}

#[test]
fn only_recorded_starts_appear_and_the_clock_keeps_moving_past_the_actual_end() {
    let mut state = Example::load().state;
    state.jobs.truncate(1);
    state.timeline = Timeline::default();
    state.now = BASE as f64 / 1000.0;
    let job = &mut state.jobs[0];
    job.id = "J1".into();
    job.batch = None;
    job.state = JobState::Waiting;
    job.machine = Some(state.machines[0].id.clone());
    job.cores = Some(3);
    job.start = Some(state.now);
    job.end = Some(state.now + 5000.0);
    job.ended_at = None;
    let mut page = Memory::default();
    assert!(view(&mut page, &state).lanes.iter().all(|lane| lane.clips.is_empty()));
    state.jobs[0].state = JobState::Running;
    let started = view(&mut page, &state);
    let first = &started.lanes[0].clips[0];
    assert_eq!((first.left, first.width), (started.now, 0.0));
    let mut next = state.jobs[0].clone();
    next.id = "J2".into();
    state.now += 0.1;
    next.start = Some(state.now);
    state.jobs.push(next);
    state.jobs[0].state = JobState::Stopping;
    let active = view(&mut page, &state);
    assert!(active.show_now);
    let first = &active.lanes[0].clips[0];
    assert_eq!(first.left + first.width, active.now);
    assert_eq!(bands(&active, "J2"), [(3, 3)]);
    state.machines[0].core_limit = 1;
    state.jobs.reverse();
    state.jobs[1].state = JobState::Stopped;
    state.jobs[1].ended_at = Some(state.now);
    state.now += 0.2;
    let partly_done = view(&mut page, &state);
    assert_eq!(partly_done.lanes[0].rows, 1);
    assert_eq!(bands(&partly_done, "J1"), [(0, 1)]);
    assert!(bands(&partly_done, "J2").is_empty());
    assert!(partly_done.lanes[0].progress.is_empty());
    state.machines[0].core_limit = 6;
    let mut interrupted = state.clone();
    interrupted.jobs[0].state = JobState::Waiting;
    let mut attempt = record("J2", 100, 300, 3);
    attempt.source = "Attempt 1".into();
    attempt.state = JobState::Stopped;
    let key = timeline::job_key(&attempt);
    interrupted.timeline = history(vec![attempt]).timeline;
    let stopped = view(&mut page, &interrupted);
    assert_eq!(bands(&stopped, &key), [(3, 3)]);
    assert!(bands(&stopped, "J2").is_empty());
    state.jobs[0].state = JobState::Done;
    state.jobs[0].ended_at = Some(state.now);
    state.now += 10_000.0;
    state.timeline = history(vec![record("J2", 100, 300, 3)]).timeline;
    let done = view(&mut page, &state);
    assert!(done.show_now && done.live && done.now == 1.0);
    assert!(done.lanes[0].progress.is_empty());
    assert_eq!(done.lanes[0].clips.len(), 2);
    assert_eq!(bands(&done, "J2"), [(3, 3)]);
    let a = &done.lanes[0].clips[0];
    let b = &done.lanes[0].clips[1];
    assert!(!a.archive && !b.archive);
    assert!(b.left + b.width < 0.0001);
    assert!((a.width * 2.0 - b.width).abs() < 1e-8);
    state.jobs.remove(0);
    assert_eq!(bands(&view(&mut page, &state), "0:J2"), [(3, 3)]);
}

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
    page.act(QueueIntent::Find { text: "J3".into() }, &state);
    let filtered = page.view(&state).schedule;
    assert_eq!(all.gaps, filtered.gaps);
    assert_eq!(filtered.lanes[0].clips, [all.lanes[0].clips[1].clone()]);
    assert!(filtered.lanes[1].clips.is_empty());
    page.act(QueueIntent::Find { text: String::new() }, &state);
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

#[test]
fn progress_uses_the_largest_piece_and_next_up_stacks_separately_before_filtering() {
    let mut state = Example::load().state;
    state.jobs.truncate(3);
    state.machines.truncate(1);
    state.machines[0].cores = 6;
    state.machines[0].core_limit = 6;
    state.timeline = history(vec![record("J1", 0, 100_000, 1), record("J2", 1, 720_000, 2)]).timeline;
    state.now = BASE as f64 / 1000.0 + 900.0;
    for (job, id) in state.jobs.iter_mut().zip(["J3", "J4", "J5"]) {
        job.id = id.into();
        job.batch = None;
        job.state = JobState::Waiting;
        job.paused = false;
        job.start = None;
    }
    let machine = state.machines[0].id.clone();
    let active = &mut state.jobs[0];
    active.machine = Some(machine.clone());
    active.cores = Some(4);
    active.state = JobState::Running;
    active.start = Some(state.now - 210.0);
    active.end = Some(state.now + 99_999.0);
    active.percent = 37;
    state.next_up = vec![
        Candidate { id: "J5".into(), machine: machine.clone(), cores: 1, memory: 3, gpu: false },
        Candidate { id: "J4".into(), machine, cores: 5, memory: 8, gpu: true },
    ];
    let mut page = Memory::default();
    page.act(QueueIntent::Open { id: "J3".into() }, &state);
    let all = view(&mut page, &state);
    let lane = &all.lanes[0];
    assert_eq!(bands(&all, "J3"), [(0, 1), (3, 3)]);
    assert_eq!(lane.rows, 6);
    assert_eq!((lane.plot_height, lane.min_height), (80, 64));
    let [chip] = lane.progress.as_slice() else { panic!() };
    assert_eq!((chip.top, chip.rows, chip.percent), (3, 3, 37));
    assert!(chip.picked && chip.about.contains("37%"));
    for clip in lane.clips.iter().filter(|clip| clip.job == "J3") {
        assert!(clip.picked && clip.hue == chip.hue && clip.left + clip.width == 1.0);
        assert!(clip.more[0].contains("elapsed") && !clip.more[0].contains('%'));
    }
    let [first, second] = lane.next_up.as_slice() else { panic!() };
    assert_eq!((&*first.job, first.top, first.rows), ("J5", 0, 1));
    assert_eq!((&*second.job, second.top, second.rows), ("J4", 1, 5));
    assert!(second.about.contains("8 GB · GPU"));
    assert!(lane.clips.iter().all(|c| c.look != Look::Waiting));
    state.machines[0].core_limit = 5;
    let trimmed = view(&mut page, &state);
    assert_eq!(bands(&trimmed, "J3"), [(0, 1), (3, 2)]);
    let chip = &trimmed.lanes[0].progress[0];
    assert_eq!((chip.top, chip.rows), (3, 2));
    assert_eq!(trimmed.lanes[0].next_up[1].rows, 4);
    state.machines[0].core_limit = 1;
    let single = view(&mut page, &state);
    let chip = &single.lanes[0].progress[0];
    assert_eq!((chip.top, chip.rows), (0, 1));
    let [next] = single.lanes[0].next_up.as_slice() else { panic!() };
    assert_eq!((&next.job, next.top, next.rows), (&first.job, 0, 1));
    state.machines[0].core_limit = 6;
    assert_eq!(view(&mut page, &state), all);
    page.axis.focus(0.1);
    let earlier = view(&mut page, &state);
    assert!(!earlier.show_now && bands(&earlier, "J3").is_empty());
    assert_eq!(earlier.lanes[0].progress, lane.progress);
    assert_eq!(earlier.lanes[0].next_up, lane.next_up);
    page.act(QueueIntent::Open { id: "J4".into() }, &state);
    page.act(QueueIntent::Find { text: "J4".into() }, &state);
    let filtered = view(&mut page, &state);
    let shown = &filtered.lanes[0];
    assert_eq!(shown.resources, lane.resources);
    assert_eq!(shown.plot_height, lane.plot_height);
    assert!(shown.progress.is_empty() && shown.clips.is_empty());
    assert_eq!(shown.next_up, [Clip { picked: true, ..second.clone() }]);
    assert_eq!(filtered.detail, second.about);
}
