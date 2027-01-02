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
    assert_eq!(waiting.rows[0].runtime, "COMSOL");
    assert_eq!(waiting.rows[0].started, "—");
    assert!(waiting.rows[0].progress.more.is_empty() && waiting.finish.is_empty());
    let priorities = waiting.rows[0].controls.fields.iter().find(|f| f.kind == QueueFieldKind::Priority).unwrap();
    assert_eq!(priorities.options.iter().map(|o| o.hue).collect::<Vec<_>>(), [Some(3), Some(2), Some(0), Some(5)]);
    assert_eq!(priorities.options.iter().find(|o| o.picked).unwrap().hue, Some(waiting.rows[0].priority_hue));
    assert_eq!(
        priorities.options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(),
        ["Cutoff", "High", "Mid", "Low"]
    );
    let (_, change) = guarded(page.act(edit(&waiting.rows[0].controls, QueueEdit::Cutoff), &state));
    assert_eq!(change.priority, Some(queue::Priority::Cutoff));

    state.jobs[0].state = JobState::Running;
    state.jobs[0].start = Some(state.now - 0.125);
    let running = page.view(&state);
    assert_eq!(value(preview(&running), "Peak RAM"), Some("Unavailable"));
    assert!(running.rows.is_empty() && running.bulk.is_none());
    let clip = &running.schedule.lanes[0].clips[0];
    assert_eq!(clip.hue, waiting.rows[0].hue);
    assert_eq!(clip.hue, running.selected.as_ref().unwrap().hue);
    assert_eq!(clip.rows, 1);
    assert_eq!(clip.cores, "3 cores");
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
    other.python = true;
    other.replay = false;
    stopped.machine.clear();
    stopped.machine_name = "Unassigned".into();
    stopped.cores = None;
    stopped.start_ms = None;
    stopped.state = JobState::Stopped;
    let mut page = Memory::default();
    let view = page.view(&state);
    let runtimes = view.finished.iter().map(|row| row.runtime.as_str()).collect::<Vec<_>>();
    assert_eq!(runtimes, ["Replay", "COMSOL", "Python", "Replay"]);
    let initial = view.timeline;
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
    assert_eq!(other.runs[0].detail, "done · 1 core · Python");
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
fn chart_loads_a_dense_window_without_expanding_the_history_list() {
    let base = 1_700_000_000_000_i64;
    let mut state = State { timeline: runs(616, 0), now: (base + 617_000) as f64 / 1000., ..Default::default() };
    let mut page = Memory::for_window(None);
    let list = request(page.refresh(&state));
    assert!(page.answered(&list, &report(json!(runs(616, 60)))));
    let _ = page.desktop(&state);
    let index = page.chart_request(&state).unwrap();
    assert_eq!(index, queue::Request::TimelinePeriods.into());
    assert!(
        page.answered(&index, &report(json!([[base - 1_800_000, base - 1_799_000], [base + 855, base + 616_000]])))
    );
    let all: Vec<_> = (0..616).step_by(60).flat_map(|i| runs(616, i).runs).collect();
    for (i, chunk) in all.chunks(256).enumerate() {
        let view = page.desktop(&state);
        assert!(view.schedule.earlier);
        assert_eq!(view.schedule.lanes[0].clips.len(), 120);
        let query = page.chart_request(&state).unwrap();
        assert_eq!(
            query,
            queue::Request::TimelineRange { from_ms: base - 283_000, until_ms: i64::MAX, offset: (i * 256) as u64 }
                .into()
        );
        assert_eq!(page.chart_request(&state), None);
        assert!(page.answered(&query, &report(json!({"runs":chunk,"more":i<2}))));
    }
    let view = page.desktop(&state);
    assert_eq!(view.schedule.lanes[0].clips.len(), 616);
    assert_eq!(view.finished.len(), 120);
    let first = &view.schedule.lanes[0].clips[0];
    assert!(first.about.contains("J1"));
    page.act(QueueIntent::Open { id: first.job.clone() }, &state);
    assert_eq!(preview(&page.desktop(&state)).display_id, "J1");
    state.now += 1.;
    state.timeline = runs(617, 0);
    page.refresh(&state);
    assert_eq!(page.desktop(&state).schedule.lanes[0].clips.len(), 617);
    assert_eq!(page.chart_request(&state), None);
    page.act(QueueIntent::Pan { forward: false }, &state);
    let earlier = page.desktop(&state);
    assert!(earlier.schedule.later);
    assert!(
        matches!(page.chart_request(&state),Some(Request::Queue(queue::Request::TimelineRange{from_ms,until_ms,..})) if from_ms<base-283_000 && until_ms<base+617_000)
    );
}

#[test]
fn compressed_range_reaches_across_a_long_idle_gap() {
    let base = 1_700_000_000_000_i64;
    let state = State { timeline: runs(150, 0), now: (base + 9_000_000) as f64 / 1000., ..Default::default() };
    let mut page = Memory::for_window(None);
    page.refresh(&state);
    page.act(QueueIntent::CompressIdle { enabled: true }, &state);
    let _ = page.desktop(&state);
    let index = page.chart_request(&state).unwrap();
    page.answered(&index, &report(json!([[base + 855, base + 150_000]])));
    assert!(!page.desktop(&state).schedule.gaps.is_empty());
    assert!(
        matches!(page.chart_request(&state),Some(Request::Queue(queue::Request::TimelineRange{from_ms,..})) if from_ms<=base+855)
    );
}
