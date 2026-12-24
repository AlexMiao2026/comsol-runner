use super::*;
use crate::example::Example;
use crate::queue::QueueIntent;
use crate::shared::Next;
use comsolq_shared::queue::{JobState, Timeline};

const BASE: i64 = 1_700_000_000_000;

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
        now: (BASE / 1000 + 86_400) as f64,
        timeline: Timeline { total: runs.len() as u64, runs },
        ..State::default()
    }
}

fn bands(schedule: &Schedule, id: &str) -> Vec<(u32, u32)> {
    schedule.lanes.iter().flat_map(|lane| &lane.clips).filter(|c| c.job == id).map(|c| (c.top, c.rows)).collect()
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
    let state = history(vec![record("J1", 0, 92_000, 1), record("J2", 21_000, 21_000, 2), second]);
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
    assert!((zoom.lanes[1].clips[0].width - 0.2).abs() < 1e-10);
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
    page.act(QueueIntent::Live, &state);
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
    assert_eq!(smallest.lanes[0].clips[0].width, 0.9);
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
    let mut no_start = record("J3", 0, 10_000, 1);
    no_start.start_ms = None;
    no_start.cores = None;
    no_start.state = JobState::Stopped;
    let mut stopped = record("J2", 206, 208, 4);
    stopped.state = JobState::Stopped;
    let state = history(vec![first.clone(), first, other, stopped, no_start, record("J4", 208, 209, 4)]);
    let mut page = Memory::default();
    let all = page.view(&state).schedule;
    assert!(!all.show_now && all.clock.is_empty() && !all.earlier && !all.later);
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
fn only_recorded_starts_appear_and_the_clock_stops_at_the_actual_end() {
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
    assert_eq!(bands(&partly_done, "J2"), [(3, 3)]);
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
    assert!(!done.show_now);
    assert_eq!(done.lanes[0].clips.len(), 2);
    assert_eq!(bands(&done, "J2"), [(3, 3)]);
    let a = &done.lanes[0].clips[0];
    let b = &done.lanes[0].clips[1];
    assert!(!a.archive && !b.archive);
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
    assert!(schedule.earlier && !schedule.later && !schedule.show_now);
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
    assert!(!latest.show_now && !latest.later);
}
