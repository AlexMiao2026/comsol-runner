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
    assert_eq!((desktop.rows, laptop.rows), (2, 1));
    assert_eq!(laptop.system, System::Mac);
    assert_eq!((desktop.clips.len(), laptop.clips.len()), (3, 1));
    let a = &desktop.clips[0];
    let b = &laptop.clips[0];
    assert_eq!((a.left, a.width), (b.left, b.width));
    assert!(a.width > 0.8 && a.archive && b.archive && a.job != b.job);
    assert_eq!(desktop.clips[1].top, 1, "even one overlapping millisecond needs its own slots");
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
    let all = view(&mut page, &state);
    assert_eq!(all.lanes[0].rows, 3);
    assert_eq!(bands(&all, "0:J4"), [(0, 1)]);
    assert!(all.lanes[0].clips.last().unwrap().about.contains("Slots 1–2, 5–6"));
    page.act(QueueIntent::TimelineFind { text: "J4".into() }, &state);
    let filtered = view(&mut page, &state);
    assert_eq!(filtered.lanes[0].clips.len(), 1);
    assert_eq!(bands(&filtered, "0:J4"), [(0, 1)]);
    assert_eq!(filtered.lanes[0].rows, 1);
    assert!(filtered.lanes[0].clips[0].about.contains("Slots 1–2, 5–6"));
    page.act(QueueIntent::TimelineFind { text: String::new() }, &state);
    state.timeline.runs.push(record("J5", -5, 15, 3));
    state.timeline.total += 1;
    let more = view(&mut page, &state);
    assert_eq!(bands(&more, "0:J4"), [(1, 1)]);
    assert_eq!(bands(&more, "0:J5"), [(0, 1)]);
    assert_eq!(more.lanes[0].rows, 4);
    assert!(more.lanes[0].clips.last().unwrap().about.contains("Slots 1–2, 5–6"));
}

#[test]
fn recorded_concurrency_survives_a_lower_core_limit_and_reopening() {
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
    assert_eq!(full.schedule.lanes[0].rows, 3);
    assert_eq!(bands(&full.schedule, "0:J3"), [(2, 1)]);
    let original = &full.schedule.lanes[0];
    assert!(original.clips[1].about.contains("Slots 16–19"));
    assert!(original.clips[2].about.contains("Slots 20–34"));
    for limit in [16, 1] {
        state.machines[0].core_limit = limit;
        let limited = page.view(&state);
        let lane = &limited.schedule.lanes[0];
        assert_eq!(lane.core_usage, format!("0 / {limit} cores"));
        assert_eq!(lane.rows, 3);
        assert_eq!(lane.clips, original.clips);
        assert_eq!(limited.schedule.range, full.schedule.range);
        assert_eq!(limited.timeline, full.timeline);
        assert_eq!(limited.finished, full.finished);
        assert_eq!(Memory::default().desktop(&state).schedule.lanes[0].clips, original.clips);
    }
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
    page.act(QueueIntent::TimelineLook { look: Look::Running }, &state);
    let filtered = page.view(&state);
    assert!(filtered.active.is_empty() && filtered.schedule.lanes[remote].clips.is_empty());
    state.machines[remote].online = true;
    let restored = page.view(&state);
    assert_eq!(restored.active[0].status, "Solving");
    assert!(!restored.active[0].last_seen);
    assert_eq!(restored.counts[0].jobs, 1);
    assert_eq!(bands(&restored.schedule, &id), bands(&connected.schedule, &id));
    assert_eq!(restored.schedule.lanes[remote].progress.len(), 1);
    assert_eq!(restored.schedule.lanes[remote].settings.as_ref(), Some(&state.machines[remote].id));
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
    assert_eq!(bands(&active, "J2"), [(1, 1)]);
    state.machines[0].core_limit = 1;
    state.jobs.reverse();
    state.jobs[1].state = JobState::Stopped;
    state.jobs[1].ended_at = Some(state.now);
    state.now += 0.2;
    let partly_done = view(&mut page, &state);
    assert_eq!(partly_done.lanes[0].rows, 1);
    assert_eq!(bands(&partly_done, "J1"), [(0, 1)]);
    assert_eq!(bands(&partly_done, "J2"), [(0, 1)]);
    assert_eq!(partly_done.lanes[0].core_usage, "3 / 1 cores");
    let [progress] = partly_done.lanes[0].progress.as_slice() else { panic!() };
    assert_eq!(progress.job, "J2");
    assert!(progress.about.contains("Slots 4–6"));
    state.machines[0].core_limit = 6;
    let mut interrupted = state.clone();
    interrupted.jobs[0].state = JobState::Waiting;
    let mut attempt = record("J2", 100, 300, 3);
    attempt.source = "Attempt 1".into();
    attempt.state = JobState::Stopped;
    let key = timeline::job_key(&attempt);
    interrupted.timeline = history(vec![attempt]).timeline;
    let stopped = view(&mut page, &interrupted);
    assert_eq!(bands(&stopped, &key), [(0, 1)]);
    let attempt_lane = stopped.lanes.iter().find(|lane| lane.clips.iter().any(|c| c.job == key)).unwrap();
    assert!(attempt_lane.clips[0].about.contains("Slots 4–6"));
    assert!(bands(&stopped, "J2").is_empty());
    state.jobs[0].state = JobState::Done;
    state.jobs[0].ended_at = Some(state.now);
    state.now += 10_000.0;
    state.timeline = history(vec![record("J2", 100, 300, 3)]).timeline;
    let done = view(&mut page, &state);
    assert!(done.show_now && done.live && done.now == 1.0);
    assert!(done.lanes[0].progress.is_empty());
    assert_eq!(done.lanes[0].clips.len(), 2);
    assert_eq!(bands(&done, "J2"), [(0, 1)]);
    let a = &done.lanes[0].clips[0];
    let b = &done.lanes[0].clips[1];
    assert!(!a.archive && !b.archive);
    assert!(b.left + b.width < 0.0001);
    assert!((a.width * 2.0 - b.width).abs() < 1e-8);
    state.jobs.remove(0);
    let archived = view(&mut page, &state);
    assert_eq!(bands(&archived, "0:J2"), [(0, 1)]);
}

#[test]
fn progress_shares_one_row_with_a_split_run_and_next_up_stacks_separately() {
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
    assert_eq!(bands(&all, "J3"), [(0, 1)]);
    assert_eq!(lane.rows, 2);
    assert_eq!((lane.plot_height, lane.min_height), (223, 100));
    let [chip] = lane.progress.as_slice() else { panic!() };
    assert_eq!((chip.top, chip.rows, chip.percent), (0, 1, 37));
    assert!(chip.picked && chip.about.contains("37%"));
    for clip in lane.clips.iter().filter(|clip| clip.job == "J3") {
        assert!(clip.picked && clip.hue == chip.hue && clip.left + clip.width == 1.0);
        assert!(clip.more[0].contains("elapsed") && !clip.more[0].contains('%'));
    }
    let [first, second] = lane.next_up.as_slice() else { panic!() };
    assert_eq!((&*first.job, first.top, first.rows), ("J5", 0, 1));
    assert_eq!((&*second.job, second.top, second.rows), ("J4", 1, 1));
    assert!(second.about.contains("8 GB · GPU"));
    assert!(lane.clips.iter().all(|c| c.look != Look::Waiting));
    state.machines[0].core_limit = 5;
    let trimmed = view(&mut page, &state);
    assert_eq!(bands(&trimmed, "J3"), [(0, 1)]);
    let chip = &trimmed.lanes[0].progress[0];
    assert_eq!((chip.top, chip.rows), (0, 1));
    assert_eq!(trimmed.lanes[0].next_up[1].cores, "5 cores");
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
    page.act(QueueIntent::TimelineFind { text: "J4".into() }, &state);
    let filtered = view(&mut page, &state);
    let shown = &filtered.lanes[0];
    assert_eq!(shown.resources, lane.resources);
    assert_eq!(shown.meters, lane.meters);
    assert_eq!(shown.plot_height, lane.plot_height);
    assert!(shown.progress.is_empty() && shown.clips.is_empty());
    assert_eq!(shown.next_up, [Clip { top: 0, picked: true, ..second.clone() }]);
    assert_eq!(filtered.detail, second.about);
    page.act(QueueIntent::ShowNext { enabled: false }, &state);
    let hidden = view(&mut page, &state);
    let idle = &hidden.lanes[0];
    assert!(idle.next_up.is_empty() && idle.clips.is_empty());
    assert_eq!(idle.rows, 1);
}

#[test]
fn three_concurrent_jobs_use_three_readable_rows_on_either_computer() {
    let mut state = Example::load().state;
    state.jobs.truncate(3);
    state.timeline = Timeline::default();
    state.next_up = Default::default();
    for machine in &state.machines {
        for (job, cores) in state.jobs.iter_mut().zip([2, 2, 4]) {
            job.state = JobState::Running;
            job.machine = Some(machine.id.clone());
            job.cores = Some(cores);
            job.start = Some(state.now - 10.);
            job.ended_at = None;
        }
        let schedule = view(&mut Memory::default(), &state);
        let lane = schedule.lanes.iter().find(|lane| lane.id == machine.id).unwrap();
        assert_eq!(lane.core_usage, format!("8 / {} cores", machine.core_limit));
        assert_eq!(lane.meters[0].caption, "8 booked");
        assert_eq!((lane.rows, lane.clips.len(), lane.progress.len()), (3, 3, 3));
        assert!(lane.min_height / lane.rows >= 26);
        assert_eq!(lane.clips.iter().map(|c| c.top).collect::<Vec<_>>(), [0, 1, 2]);
        assert!(lane.bars.is_empty());
    }
}
