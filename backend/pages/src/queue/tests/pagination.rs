#[test]
fn only_missing_local_runs_load_once_and_keep_search_logs_files_and_rerun() {
    let state = with_recent_jobs(64);
    let mut page = Memory::default();
    let timeline = request(page.refresh(&state));
    let mut older = runs(64, 60);
    let id = "J4.2";
    for (run, source) in older.runs.iter_mut().zip(["", "Attempt 1", "Studio"]) {
        run.id = id.into();
        run.source = source.into();
    }
    assert!(page.answered(&timeline, &report(json!(older))));
    let metadata = request(page.refresh(&state));
    assert!(matches!(action(Next::Ask(metadata.clone()), false),
        Action::Show { jobs, lines: None, follow: false } if jobs == [id, "J1"]));
    assert_eq!(page.refresh(&state), Next::Draw);
    let old = |number| {
        json!({
            "id":number, "state":"done", "name":"Fan cover", "file":"Housing.java", "project":"fan-noise",
            "agent":"Codex", "params":{"spacing":"42[mm]"}, "priority":"medium", "machine":"local", "cores":1,
            "endedAt":1700000004.0, "start":1700000003.855
        })
    };
    // J1 was replaced by J65. Its record stays read-only.
    assert!(page.answered(&metadata, &report(json!({"jobs":[old(id),old("J65")]}))));
    assert_eq!(page.refresh(&state), Next::Draw);
    let view = page.view(&state);
    assert_eq!(view.finished.len(), 64);
    assert_eq!(view.finished.iter().filter(|row| row.archive).count(), 3);
    for row in view.finished.iter().filter(|row| row.archive) {
        assert_eq!(page.act(QueueIntent::Open { id: row.id.clone() }, &state), Next::Draw);
        assert_eq!(page.act(command(&row.id, QueueCommand::Again), &state), Next::Draw);
        assert_eq!(page.act(QueueIntent::Files { job: row.id.clone() }, &state), Next::Draw);
    }
    for text in ["Housing.java", "spacing 42"] {
        page.act(QueueIntent::Find { text: text.into() }, &state);
        page.act(QueueIntent::TimelineFind { text: text.into() }, &state);
        let view = page.view(&state);
        let [row] = view.finished.as_slice() else { panic!() };
        let [clip] = view.schedule.lanes[0].clips.as_slice() else { panic!() };
        assert!(!row.archive && !clip.archive && row.id == id && clip.job == id);
        assert_eq!(row.controls.buttons[0].command, QueueCommand::Again);
    }
    let log = request(page.act(QueueIntent::Open { id: id.into() }, &state));
    assert!(matches!(action(Next::Ask(log.clone()), false), Action::Show { jobs, lines: Some(_), .. } if jobs == [id]));
    assert!(page.answered(&log, &report(json!({"jobs":[{"id":id, "log":["Finished"]}]}))));
    let view = page.view(&state);
    assert_eq!(view.finished[0].detail.as_ref().unwrap().facts.as_ref().unwrap().log, "Finished");
    assert!(view.schedule.lanes[0].clips[0].picked);
    assert_eq!(page.act(QueueIntent::Files { job: id.into() }, &state), Next::Show(PageName::Files, "J4".into()));
    assert!(matches!(action(page.act(command(id, QueueCommand::Again), &state), false),
        Action::Again { jobs, .. } if jobs == [id]));
}

#[test]
fn project_choices_filter_counts_rows_and_slots_independently() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let all = page.view(&state);
    for project in ["fan-noise", "layer-stack", "snap-clip"] {
        let previous = page.view(&state);
        page.act(QueueIntent::Project { name: project.into() }, &state);
        let shown = page.view(&state);
        let choices = shown.projects.iter().filter(|p| p.choice.picked).map(|p| p.choice.name.as_str());
        assert_eq!(choices.collect::<Vec<_>>(), [project]);
        assert!(shown.active.iter().chain(&shown.rows).chain(&shown.finished).all(|row| row.project == project));
        for count in &shown.counts {
            let expected = state.jobs.iter().filter(|job| job.project == project && fits(count.look, job)).count();
            assert_eq!(count.jobs, expected as u64);
        }
        assert_eq!(shown.schedule, previous.schedule);
        assert_eq!(shown.timeline_counts, previous.timeline_counts);
        page.act(QueueIntent::TimelineProject { name: project.into() }, &state);
        let both = page.view(&state);
        assert_eq!(both.timeline_counts, shown.counts);
        assert_eq!(both.rows, shown.rows);
        assert_eq!(both.finished, shown.finished);
        for (lane, original) in both.schedule.lanes.iter().zip(&all.schedule.lanes) {
            for (visible, source) in [
                (&lane.clips, &original.clips),
                (&lane.progress, &original.progress),
                (&lane.next_up, &original.next_up),
            ] {
                let expected = source
                    .iter()
                    .filter(|clip| state.jobs.iter().any(|job| job.project == project && job.id == clip.job));
                let mut expected = expected.cloned().collect::<Vec<_>>();
                for (clip, before) in visible.iter().zip(&mut expected) {
                    assert!(clip.top <= before.top && clip.top + clip.rows <= lane.rows);
                    before.top = clip.top;
                }
                assert_eq!(visible, &expected);
            }
        }
    }
    page.act(QueueIntent::Project { name: String::new() }, &state);
    page.act(QueueIntent::TimelineProject { name: String::new() }, &state);
    assert_eq!(page.view(&state), all);
    page.act(QueueIntent::Project { name: "fan-noise".into() }, &state);
    let mut other = state.clone();
    other.projects.retain(|name| name != "fan-noise");
    other.jobs.retain(|job| job.project != "fan-noise");
    other.timeline = queue::Timeline::default();
    let cleared = page.view(&other);
    assert!(!cleared.rows.is_empty() && cleared.projects.iter().all(|p| !p.choice.picked));
}

#[test]
fn an_imported_project_outside_the_loaded_pages_has_its_full_counts_and_reaches_its_first_run() {
    let mut state = with_recent_jobs(181);
    let name = "motor-mount";
    state.run_counts = Some(queue::RunCounts { done: 180, failed: 1, stopped: 0 });
    state.project_counts.insert("fan-noise".into(), queue::RunCounts { done: 179, failed: 0, stopped: 0 });
    state.project_counts.insert(name.into(), queue::RunCounts { done: 1, failed: 1, stopped: 0 });
    let mut page = Memory::default();
    let all = page.view(&state);
    assert!(all.projects.iter().any(|p| p.choice.name == name));
    assert_eq!(all.timeline.title, "Run history · 181");
    let query = request(page.act(QueueIntent::Project { name: name.into() }, &state));
    page.act(QueueIntent::TimelineProject { name: name.into() }, &state);
    let selected = page.view(&state);
    assert_eq!(selected.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 1, 1, 0]);
    assert_eq!(selected.timeline.title, "Run history · 2");
    assert!(selected.finished.is_empty() && selected.timeline.more.is_empty());
    assert_eq!(query, queue::Request::Timeline { offset: 60 }.into());
    assert!(page.answered(&query, &report(json!(runs(181, 60)))));
    let query = request(page.first_project_run(&state));
    assert_eq!(query, queue::Request::Timeline { offset: 120 }.into());
    let mut third = runs(181, 120);
    for run in &mut third.runs[..2] {
        run.source = "Other".into();
        run.project = name.into();
    }
    third.runs[0].state = JobState::Failed;
    assert!(page.answered(&query, &report(json!(third))));
    assert_eq!(page.first_project_run(&state), Next::Draw);
    let shown = page.view(&state);
    assert_eq!(shown.counts, selected.counts);
    assert_eq!(shown.finished.len(), 2);
    assert_eq!(shown.schedule.lanes[0].clips.len(), 2);
    assert!(shown.timeline.more.is_empty());
    page.act(QueueIntent::Project { name: String::new() }, &state);
    page.act(QueueIntent::TimelineProject { name: String::new() }, &state);
    let reset = page.view(&state);
    assert_eq!(reset.counts, all.counts);
    assert!(!reset.timeline.more.is_empty());
}

#[test]
fn opening_the_queue_loads_the_second_page_once_and_reports_the_full_counts() {
    let counts = queue::RunCounts { done: 73, failed: 1, stopped: 1 };
    let mut state = State { run_counts: Some(counts), ..with_recent_jobs(75) };
    let mut page = Memory::default();
    let query = request(page.refresh(&state));
    assert_eq!(query, queue::Request::Timeline { offset: 60 }.into());
    assert_eq!(page.refresh(&state), Next::Draw);
    let before = page.view(&state);
    assert_eq!(before.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 73, 1, 1]);
    let mut older = runs(75, 60);
    older.runs[0].state = JobState::Failed;
    older.runs[1].state = JobState::Stopped;
    older.runs[1].start_ms = None;
    for run in &mut older.runs {
        run.source = "Second".into();
        run.system = Some("macOS".into());
        run.machine_name = "Laptop".into();
        run.project = "motor-mount".into();
    }
    assert!(page.answered(&query, &report(json!(older))));
    assert_eq!(page.refresh(&state), Next::Draw);
    state.run_counts = None;
    let view = page.view(&state);
    assert_eq!(view.counts, before.counts);
    assert!(view.timeline.more.is_empty());
    assert_eq!(view.timeline.tracks.iter().map(|track| track.runs.len()).sum::<usize>(), 75);
    assert_eq!(view.schedule.lanes.iter().map(|lane| lane.clips.len()).collect::<Vec<_>>(), [60, 14]);
    assert!(view.projects.iter().any(|p| p.choice.name == "motor-mount"));
    state.run_counts = Some(counts);
    page.act(QueueIntent::Project { name: "motor-mount".into() }, &state);
    page.act(QueueIntent::TimelineProject { name: "motor-mount".into() }, &state);
    let project = page.view(&state);
    assert_eq!(project.counts.iter().map(|c| c.jobs).collect::<Vec<_>>(), [0, 0, 13, 1, 1]);
    assert_eq!(project.timeline.title, "Run history · 15");
    assert_eq!(project.timeline.tracks.len(), 1);
    assert_eq!(project.finished.len(), 15);
    assert!(project.finished.iter().all(|row| {
        row.project == "motor-mount" && row.archive && row.system == Some(crate::shared::System::Mac) && !row.last_seen
    }));
    page.act(QueueIntent::Look { look: Look::Failed }, &state);
    page.act(QueueIntent::TimelineLook { look: Look::Failed }, &state);
    page.act(QueueIntent::Find { text: "second fan".into() }, &state);
    page.act(QueueIntent::TimelineFind { text: "second fan".into() }, &state);
    let view = page.view(&state);
    let clips: Vec<_> = view.schedule.lanes.iter().flat_map(|lane| &lane.clips).collect();
    let [clip] = clips.as_slice() else { panic!() };
    assert_eq!(clip.look, Look::Failed);
    assert_eq!(clip.job, timeline::job_key(&older.runs[0]));
    assert!(clip.archive);
    let id = clip.job.clone();
    page.act(QueueIntent::ToggleFinished, &state);
    assert_eq!(page.act(QueueIntent::Open { id: id.clone() }, &state), Next::Draw);
    let selected = page.view(&state);
    assert!(!selected.collapsed);
    assert_eq!(value(preview(&selected), "Source"), Some("Second"));
    assert_eq!(value(preview(&selected), "Peak RAM"), Some("Unavailable"));
    assert!(selected.schedule.detail.contains("Second"));
    assert!(selected.selected.is_none());
    let [row] = selected.finished.as_slice() else { panic!() };
    assert!(row.archive && row.detail.is_some() && row.controls.buttons.is_empty());
    assert_eq!(row.priority, "Unknown");
    assert_eq!(row.priority_hue, 5);
    assert_eq!(page.act(command(&id, QueueCommand::Again), &state), Next::Draw);
    assert_eq!(page.act(QueueIntent::Files { job: id }, &state), Next::Draw);
}
