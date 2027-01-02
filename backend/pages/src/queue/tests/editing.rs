#[test]
fn queen_preview_tracks_measured_peak_and_the_current_attempt_only() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let index = state.jobs.iter().position(|j| j.id == "J141").unwrap();
    let open = QueueIntent::Open { id: "J141".into() };
    let show = request(page.act(open.clone(), &state));
    let measured = |peak| {
        report(json!({"jobs":[{"id":"J141", "log":[], "peakMemory":peak, "peakCommit":6.5, "initialMemory":4.0}]}))
    };
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("Unavailable"));
    assert_eq!(value(preview(&view), "File"), Some("FanCover.java"));
    assert_eq!(value(preview(&view), "Progress"), Some("Frequency 61 of 98"));
    assert!(page.answered(&show, &measured(5.6)));
    state.jobs[index].in_use.as_mut().unwrap().memory = 5.0;
    assert_eq!(page.refresh(&state), Next::Draw);
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("5.6 GB"));
    assert_eq!(value(preview(&view), "Live RAM"), Some("5 GB"));
    assert_eq!(value(preview(&view), "Peak Commit"), Some("6.5 GB"));
    assert_eq!(value(preview(&view), "Live Commit"), Some("Unavailable"));
    assert_eq!(value(preview(&view), "RAM at start"), Some("4 GB"));
    state.jobs[index].in_use.as_mut().unwrap().commit = Some(6.3);
    assert_eq!(value(preview(&page.view(&state)), "Live Commit"), Some("6.3 GB"));
    state.jobs[index].in_use.as_mut().unwrap().memory = 7.2;
    assert_eq!(request(page.refresh(&state)), show);
    assert!(page.answered(&show, &measured(7.5)));
    assert_eq!(value(preview(&page.view(&state)), "Peak RAM"), Some("7.5 GB"));
    state.jobs[index].start = Some(state.now - 1.0);
    state.jobs[index].percent = 0;
    state.jobs[index].stage = "Uploading 62%".into();
    let uploading = page.view(&state);
    let row = uploading.active.iter().find(|row| row.id == "J141").unwrap();
    assert_eq!(row.status, "Uploading 62%");
    assert!(row.progress.percent.is_empty());
    assert_eq!(value(preview(&uploading), "Progress"), Some("Uploading 62%"));
    state.jobs[index].stage = "Building the mesh".into();
    assert_eq!(request(page.refresh(&state)), show);
    let view = page.view(&state);
    assert_eq!(value(preview(&view), "Peak RAM"), Some("Unavailable"));
    assert_eq!(value(preview(&view), "Progress"), Some("Building the mesh"));
    assert_eq!(page.act(open, &state), Next::Draw);
    assert!(page.answered(&show, &measured(9.9)));
    assert!(page.view(&state).active.iter().all(|row| row.preview.is_empty()));
    assert!(page.list(&state).rows.iter().all(|row| row.preview.is_empty()));
}

#[test]
fn python_runs_show_script_settings_and_stop_without_a_solved_model() {
    let mut state = Example::load().state;
    let job = state.jobs.iter_mut().find(|job| job.id == "J141").unwrap();
    job.file = "fit.py".into();
    job.retries = 2;
    job.retries_used = 1;
    job.params = vec![("seed_id".into(), "2".into())];
    job.stage = "Fitting".into();
    job.can_use_gpu = false;
    job.gpu = false;
    job.keep_model = None;
    let mut page = Memory::default();
    page.act(QueueIntent::Find { text: "python seed_id".into() }, &state);
    let show = request(page.act(QueueIntent::Open { id: "J141".into() }, &state));
    let data = json!({"jobs":[{"id":"J141","log":["Fitting"],"python":{
        "environment":"science", "requires":["numpy"], "inputs":["response.csv"], "outputs":["fit.json"]
    }}]});
    assert!(page.answered(&show, &report(data)));
    let view = page.view(&state);
    let [row] = view.active.as_slice() else { panic!() };
    assert_eq!(row.runtime, "Python");
    assert_eq!(row.subtitle, "Python · fit.py");
    assert_eq!(row.gpu_text, "—");
    assert!(row.about.contains("Python"));
    assert_eq!(value(row, "Parameters"), Some("seed_id=2"));
    assert_eq!(value(row, "Progress"), Some("Fitting"));
    let detail = row.detail.as_ref().unwrap();
    assert!(detail.controls.keep.is_none());
    let facts = detail.facts.as_ref().unwrap();
    assert_eq!(value(row, "Retry"), Some("1/2"));
    assert!(facts.run.iter().any(|f| f.name == "Retry" && f.value == "1/2"));
    assert_eq!(facts.log, "Fitting");
    assert!(facts.solver.is_none());
    for (name, value) in
        [("Environment", "science"), ("Requires", "numpy"), ("Inputs", "response.csv"), ("Outputs", "fit.json")]
    {
        assert!(facts.run.iter().any(|fact| fact.name == name && fact.value == value));
    }
    assert_eq!(
        page.act(QueueIntent::Files { job: row.id.clone() }, &state),
        Next::Show(PageName::Files, "J141".into())
    );
    page.act(command("J141", QueueCommand::Stop), &state);
    assert!(!page.view(&state).stop.unwrap().can_keep);
    let confirm = QueueIntent::ConfirmStop { keep: false, note: String::new() };
    assert!(matches!(action(page.act(confirm, &state), false), Action::Stop { keep: false, .. }));
}

#[test]
fn editing_a_waiting_selection_refreshes_events_once_per_change() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let index = state.jobs.iter().position(|j| j.id == "J145").unwrap();
    let show = request(page.act(QueueIntent::Open { id: "J145".into() }, &state));
    let answer = |event| report(json!({"jobs":[{"id":"J145", "log":[], "events":[event]}]}));
    assert!(page.answered(&show, &answer("Submitted")));
    for change in ["Cores", "Priority", "Pause"] {
        let job = &mut state.jobs[index];
        match change {
            "Cores" => job.set.cores = Some(3),
            "Priority" => job.priority = queue::Priority::Low,
            _ => job.paused = !job.paused,
        }
        assert_eq!(request(page.refresh(&state)), show);
        assert!(page.answered(&show, &answer(change)));
        assert_eq!(page.refresh(&state), Next::Draw);
        let view = page.view(&state);
        assert_eq!(preview(&view).detail.as_ref().unwrap().facts.as_ref().unwrap().events, [change]);
    }
}

#[test]
fn finished_clips_reveal_their_own_run_even_after_collapsing_finished() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let open = QueueIntent::Open { id: "J142.1".into() };
    page.act(QueueIntent::ToggleFinished, &state);
    let show = request(page.act(open.clone(), &state));
    let result = report(json!({"jobs":[{"id":"J142.1", "log":[], "peakMemory":3.6}]}));
    assert!(page.answered(&show, &result));
    let view = page.view(&state);
    assert!(!view.collapsed);
    assert_eq!(preview(&view).id, "J142.1");
    assert_eq!(value(preview(&view), "Peak RAM"), Some("3.6 GB"));
    assert!(view.schedule.lanes.iter().flat_map(|l| l.clips.iter().chain(&l.progress)).all(|c| c.menu.is_none()));
    page.act(QueueIntent::ToggleFinished, &state);
    page.act(open.clone(), &state);
    let view = page.view(&state);
    assert!(!view.collapsed);
    assert_eq!(preview(&view).id, "J142.1");
    page.act(open, &state);
    assert!(page.view(&state).finished.iter().all(|row| row.preview.is_empty()));
    page.act(QueueIntent::Open { id: "J139".into() }, &state);
    let failed = page.view(&state);
    assert!(value(preview(&failed), "Note").unwrap().contains("did not converge"));
    assert_eq!(value(preview(&failed), "Peak RAM"), Some("Unavailable"));
}

#[test]
fn edits_keep_the_runs_and_values_shown_before_a_new_frame() {
    use comsolq_shared::work::EditState;

    let mut state = Example::load().state;
    let mut page = Memory::default();
    let index = state.jobs.iter().position(|j| j.id == "J145").unwrap();
    state.jobs[index].set.cores = Some(4);
    page.act(QueueIntent::Tick { id: "J145".into(), ticked: true }, &state);
    let original = EditState::of(&state.jobs[index]);
    let controls = page.desktop(&state).bulk.unwrap().controls;
    let cores = QueueEdit::Cores { count: Some(2) };
    let submit = |page: &mut Memory, state: &State, controls: &QueueControls| {
        let next = page.act(edit(controls, cores.clone()), state);
        let Action::GuardedSet { expected, change } = action(next, false) else { panic!() };
        assert_eq!(change.cores, Some(Setting::Fixed(2)));
        expected
    };
    state.now += 2.0;
    assert_eq!(page.desktop(&state).bulk.unwrap().controls.expected, controls.expected);
    state.jobs[index].set.cores = Some(8);
    let fresh = page.desktop(&state).bulk.unwrap().controls;
    assert_eq!(submit(&mut page, &state, &controls), std::slice::from_ref(&original));
    assert_eq!(submit(&mut page, &state, &fresh), [EditState::of(&state.jobs[index])]);

    page.act(QueueIntent::TickAll { ticked: false }, &state);
    page.act(QueueIntent::Tick { id: "J142".into(), ticked: true }, &state);
    state.jobs[index].state = JobState::Running;
    assert_ne!(page.desktop(&state).bulk.unwrap().controls.expected, controls.expected);
    assert_eq!(submit(&mut page, &state, &controls), std::slice::from_ref(&original));
    state.jobs[index].id = "J999".into();
    assert_eq!(submit(&mut page, &state, &controls), [original]);

    for expected in ["", "[]", "not a snapshot"] {
        let intent = QueueIntent::Edit { expected: expected.into(), value: QueueEdit::High };
        assert!(matches!(page.act(intent, &state), Next::Refuse(_)));
    }
    assert!(serde_json::from_value::<QueueIntent>(json!({"edit":{"target":"J145","value":"high"}})).is_err());
}

#[test]
fn jobs_batches_and_runs_edit_only_the_right_fields_and_runs() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let open = page.act(QueueIntent::Open { id: "J142.15".into() }, &state);
    assert!(matches!(action(open, false), Action::Show { jobs, lines: Some(_), .. } if jobs == ["J142.15"]));
    let view = page.view(&state);
    let row = view.rows.iter().find(|r| r.id == "J142").unwrap();
    assert!(row.movable);
    let kinds = |controls: &QueueControls| controls.fields.iter().map(|f| f.kind).collect::<Vec<_>>();
    use QueueFieldKind::{Cores, Machine, Memory as Ram, Priority};
    assert_eq!(kinds(&row.controls), [Machine, Cores, Ram, Priority]);
    let controls = &row.detail.as_ref().unwrap().controls;
    assert_eq!(controls.target.as_deref(), Some("J142.15"));
    assert_eq!(kinds(controls), [Machine, Cores, Ram, Priority]);
    let set = page.act(edit(&row.controls, QueueEdit::Cores { count: None }), &state);
    let (jobs, change) = guarded(set);
    assert_eq!(jobs, (14..=24).map(|i| format!("J142.{i}")).collect::<Vec<_>>());
    assert_eq!(change, Changes { cores: Some(Setting::Auto), ..Default::default() });
    let set = page.act(edit(controls, QueueEdit::Memory { gb: Some(12) }), &state);
    let (jobs, change) = guarded(set);
    assert_eq!(jobs, ["J142.15"]);
    assert_eq!(change.memory, Some(Setting::Fixed(12)));
    let running = view.active.iter().find(|r| r.id == "J142.13").unwrap();
    assert!(running.controls.fields.is_empty() && running.controls.expected.is_empty());
    page.act(QueueIntent::Pick { run: "J142.15".into() }, &state);
    let batch = page.view(&state);
    let detail = &preview(&batch).detail.as_ref().unwrap().controls;
    let set = page.act(edit(detail, QueueEdit::Keep { keep: true }), &state);
    let (jobs, change) = guarded(set);
    assert_eq!(jobs.len(), 11);
    assert_eq!(change.keep_model, Some(true));
    page.act(QueueIntent::Pick { run: "J142.13".into() }, &state);
    let running = page.view(&state).selected.unwrap().detail.unwrap().controls;
    let (jobs, _) = guarded(page.act(edit(&running, QueueEdit::Keep { keep: true }), &state));
    assert_eq!(jobs, ["J142.13"]);
}

#[test]
fn waiting_columns_use_the_capacity_pass_and_visible_priority_boundaries() {
    let mut state = Example::load().state;
    let plan = |id: &str| queue::Candidate { id: id.into(), machine: "mac".into(), cores: 12, memory: 16, gpu: false };
    state.next_up = vec![plan("J145"), plan("J142.14"), plan("J142.15")];
    let mut page = Memory::default();
    let view = page.view(&state);
    let [first, single, batch, other, ..] = view.rows.as_slice() else { panic!() };
    assert!(!first.boundary && single.boundary && batch.boundary && !other.boundary);
    assert_eq!(first.next_up, "—");
    assert_eq!(single.next_up, "Mac");
    assert_eq!(single.memory, "Auto ~16 GB");
    assert_eq!(single.cores, "12");
    assert_eq!(single.gpu_text, "Auto");
    assert_eq!(
        single.controls.fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(),
        ["Platform", "CPU cores", "Memory", "GPU", "Priority"]
    );
    assert!(single.controls.fields.last().unwrap().hint.contains("interrupt"));
    assert_eq!(batch.next_up, "2 of 11");
    assert!(batch.next_hint.contains("J142.15 could run next on Mac"));
    assert_eq!(batch.gpu_text, "—");
    assert_eq!(batch.memory, "Auto");
    assert_eq!(batch.cores, "Auto");
    page.act(QueueIntent::Open { id: first.id.clone() }, &state);
    let detail = page.view(&state).rows.remove(0).detail.unwrap();
    let facts = detail.facts.unwrap();
    assert!(facts.run.iter().any(|f| f.name == "RAM requested" && f.value == "Auto"));
    assert!(facts.remark.unwrap().text.contains("Interrupted jobs restart from scratch."));
    page.act(QueueIntent::Find { text: "J142".into() }, &state);
    assert!(!page.view(&state).rows[0].boundary);
}

#[test]
fn next_up_links_to_visible_rows_and_keeps_the_selected_run_when_a_batch_splits() {
    let mut state = Example::load().state;
    state.next_up = ["J145", "J142.14", "J142.15"]
        .map(|id| queue::Candidate { id: id.into(), machine: "mac".into(), cores: 2, memory: 4, gpu: false })
        .into();
    let mut page = Memory::default();
    let clips = |view: QueueView| view.schedule.lanes.into_iter().find(|lane| lane.id == "mac").unwrap().next_up;
    let initial = clips(page.view(&state));
    assert_eq!(initial.iter().map(|c| c.entry.as_str()).collect::<Vec<_>>(), ["J145", "J142", "J142"]);
    let menu = initial[2].menu.as_ref().unwrap();
    assert_eq!(menu.target.as_deref(), Some("J142.15"));
    assert!(!menu.fields.iter().any(|f| f.kind == QueueFieldKind::Gpu));
    let cores = menu.fields.iter().find(|f| f.kind == QueueFieldKind::Cores).unwrap();
    for n in [3, 5, 6] {
        let value = cores.options.iter().find(|o| o.name == n.to_string()).unwrap().edit.clone().unwrap();
        let set = page.act(edit(menu, value), &state);
        let (jobs, change) = guarded(set);
        assert_eq!(jobs, ["J142.15"]);
        assert_eq!(change.cores, Some(Setting::Fixed(n)));
    }
    page.act(QueueIntent::Open { id: initial[2].entry.clone() }, &state);
    let batch = page.view(&state);
    assert_eq!(value(preview(&batch), "Batch"), Some("11 runs queued"));
    assert_eq!(value(preview(&batch), "Peak RAM"), None);
    page.act(QueueIntent::Open { id: initial[2].job.clone() }, &state);
    page.act(QueueIntent::Find { text: "J142.15".into() }, &state);
    assert_eq!(clips(page.view(&state)).len(), initial.len());
    page.act(QueueIntent::TimelineFind { text: "J142.15".into() }, &state);
    let grouped = page.view(&state);
    assert_eq!(value(preview(&grouped), "Run"), Some("J142.15"));
    assert_eq!(value(preview(&grouped), "Note"), Some("Waiting for cores on Mac."));
    assert!(value(preview(&grouped), "Parameters").unwrap().contains("gap=1.10 mm"));
    let [row] = grouped.rows.as_slice() else { panic!() };
    assert_eq!(row.id, "J142");
    let detail = row.detail.as_ref().unwrap();
    let picked = detail.runs.as_ref().unwrap().tiles.iter().find(|tile| tile.picked).unwrap();
    assert_eq!(picked.run, "J142.15");
    let mut selected = initial[2].clone();
    selected.picked = true;
    selected.top = 0;
    assert_eq!(clips(grouped), [selected.clone()]);

    state.jobs.iter_mut().find(|job| job.id == "J142.15").unwrap().priority = queue::Priority::High;
    let split = page.view(&state);
    assert_eq!(preview(&split).id, "J142.15");
    let [row] = split.rows.as_slice() else { panic!() };
    assert_eq!(row.id, "J142.15");
    assert!(row.detail.as_ref().unwrap().runs.is_none());
    let split = clips(split);
    let [clip] = split.as_slice() else { panic!() };
    assert_eq!(clip.entry, selected.job);
    assert_eq!(clip.job, selected.job);
    assert!(clip.picked && clip.top == selected.top);
    page.act(QueueIntent::Open { id: "J142.15".into() }, &state);
    let closed = page.view(&state);
    assert!(closed.rows[0].detail.is_none() && !clips(closed)[0].picked);
}

#[test]
fn mixed_values_are_explicit_and_unusual_fixed_values_remain_selected() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let run = state.jobs.iter_mut().find(|j| j.id == "J147.1").unwrap();
    run.set.cores = Some(7);
    run.set.memory = Some(13);
    run.set.machine = None;
    run.keep_model = Some(true);
    page.act(QueueIntent::Open { id: "J147.1".into() }, &state);
    let view = page.view(&state);
    let row = view.rows.iter().find(|r| r.id == "J147").unwrap();
    for field in &row.controls.fields {
        let choice = field.options.iter().find(|o| o.picked).unwrap();
        match field.kind {
            QueueFieldKind::Cores | QueueFieldKind::Memory => {
                assert!(choice.edit.is_none() && choice.name == "Different")
            }
            QueueFieldKind::Machine => assert_eq!(choice.name, "Any"),
            QueueFieldKind::Priority => assert_eq!(choice.name, "Mid"),
            _ => panic!(),
        }
    }
    let controls = &row.detail.as_ref().unwrap().controls;
    let selected = |kind| {
        controls.fields.iter().find(|f| f.kind == kind).unwrap().options.iter().find(|o| o.picked).unwrap().name.clone()
    };
    assert_eq!(selected(QueueFieldKind::Cores), "7 cores");
    assert_eq!(selected(QueueFieldKind::Memory), "13 GB");
    page.act(QueueIntent::Pick { run: "J147.1".into() }, &state);
    let row = page.view(&state).rows.into_iter().find(|row| row.id == "J147").unwrap();
    let controls = row.detail.unwrap().controls;
    assert!(controls.keep.unwrap().mixed);
    assert_eq!(controls.target.as_deref(), Some("J147"));
}

#[test]
fn select_all_respects_the_filter_and_changes_only_live_runs() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    page.act(QueueIntent::Find { text: "J142".into() }, &state);
    page.act(QueueIntent::TickAll { ticked: true }, &state);
    let view = page.view(&state);
    assert_eq!(view.bulk.unwrap().text, "1 ticked, 11 runs");
    assert!(view.tick_all.unwrap().checked);
    page.act(QueueIntent::Find { text: String::new() }, &state);
    page.act(QueueIntent::Tick { id: "J145".into(), ticked: true }, &state);
    let view = page.view(&state);
    assert!(view.tick_all.unwrap().mixed);
    let controls = &view.bulk.unwrap().controls;
    let set = page.act(edit(controls, QueueEdit::Gpu { on: Some(true) }), &state);
    let (jobs, change) = guarded(set);
    assert_eq!(jobs, ["J145"]);
    assert_eq!(change.gpu, Some(Setting::Fixed(queue::Gpu::On)));
    let set = page.act(edit(controls, QueueEdit::High), &state);
    let (jobs, change) = guarded(set);
    assert_eq!(jobs.len(), 12);
    assert_eq!(change.priority, Some(queue::Priority::High));
    for job in state.jobs.iter_mut().filter(|j| j.submission() == "J142") {
        job.state = JobState::Done;
    }
    assert_eq!(page.view(&state).bulk.unwrap().text, "1 ticked");
    page.act(QueueIntent::TickAll { ticked: false }, &state);
    assert!(page.view(&state).bulk.is_none());
}

#[test]
fn mixed_targets_priorities_and_held_retries_are_not_edited_with_siblings() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let held = state.jobs.iter_mut().find(|j| j.id == "J143.3").unwrap();
    held.restart_after = Some("J146".into());
    held.why = "Restarts after J146.".into();
    let view = page.view(&state);
    assert_eq!(view.rows.iter().find(|r| r.id == "J143.3").unwrap().progress.text, "Restarts after J146.");
    assert!(!view.rows.iter().any(|r| r.id == "J147"));
    let row = view.rows.iter().find(|r| r.id == "J143").unwrap();
    let (jobs, _) = guarded(page.act(edit(&row.controls, QueueEdit::High), &state));
    assert_eq!(jobs, (4..=12).map(|n| format!("J143.{n}")).collect::<Vec<_>>());
    page.act(QueueIntent::Tick { id: "J143.3".into(), ticked: true }, &state);
    let controls = page.view(&state).bulk.unwrap().controls;
    let (jobs, _) = guarded(page.act(edit(&controls, QueueEdit::Low), &state));
    assert_eq!(jobs, ["J143.3"]);
    state.jobs.iter_mut().find(|j| j.id == "J143.4").unwrap().priority = queue::Priority::High;
    assert!(!page.view(&state).rows.iter().any(|r| r.id == "J143"));
}

#[test]
fn pause_resume_start_next_remove_and_again_keep_their_scope() {
    use QueueCommand::*;
    let mut state = Example::load().state;
    let mut page = Memory::default();
    state.jobs.iter_mut().find(|j| j.id == "J142.15").unwrap().paused = true;
    let run = |page: &mut Memory, id, cmd| action(page.act(command(id, cmd), &state), false);
    assert!(matches!(run(&mut page, "J142", Resume), Action::Pause { jobs, paused: false } if jobs == ["J142.15"]));
    assert!(matches!(run(&mut page, "J142", Pause), Action::Pause { jobs, paused: true } if jobs.len() == 10));
    assert!(
        matches!(run(&mut page, "J142", StartNext), Action::Move { jobs, place: Place::First, priority: None, expected: None, machine: None }
        if jobs.len() == 10 && jobs[0] == "J142.14")
    );
    assert!(matches!(run(&mut page, "J142", Remove), Action::Stop { jobs, waiting_only: true, .. }
        if jobs == (14..=24).map(|i| format!("J142.{i}")).collect::<Vec<_>>()));
    assert_eq!(page.act(command("J142.13", Remove), &state), Next::Draw);
    assert_eq!(page.act(command("J142", Again), &state), Next::Draw);
    assert!(matches!(run(&mut page, "J142.1", Again), Action::Again { jobs, .. } if jobs == ["J142.1"]));
    assert!(
        matches!(run(&mut page, "J147.1", Remove), Action::Stop { jobs, mine: false, waiting_only: true, .. } if jobs == ["J147.1"])
    );
    assert!(page.view(&state).stop.is_none());
}

#[test]
fn stopping_needs_a_fresh_confirmation_with_the_same_jobs() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let ask = command("J142", QueueCommand::Stop);
    let confirm = QueueIntent::ConfirmStop { keep: false, note: "  Check the gap  ".into() };
    assert_eq!(page.act(ask.clone(), &state), Next::Draw);
    let stop = page.view(&state).stop.unwrap();
    assert_eq!(stop.title, "Stop 12 runs?");
    assert!(stop.can_keep);
    assert!(stop.text.contains("11 waiting"));
    page.act(QueueIntent::CancelStop, &state);
    assert_eq!(page.act(confirm.clone(), &state), Next::Draw);
    page.act(ask.clone(), &state);
    state.jobs.iter_mut().find(|j| j.id == "J142.15").unwrap().state = JobState::Running;
    assert_eq!(page.act(confirm.clone(), &state), Next::Draw);
    page.act(ask, &state);
    let Action::Stop { jobs, keep, note, waiting_only: false, .. } = action(page.act(confirm, &state), false) else {
        panic!()
    };
    assert_eq!(jobs.len(), 12);
    assert!(!keep && note.as_deref() == Some("Check the gap"));
    page.act(command("J141", QueueCommand::Stop), &state);
    let confirm = QueueIntent::ConfirmStop { keep: true, note: " ".into() };
    assert!(
        matches!(action(page.act(confirm, &state), false), Action::Stop { jobs, keep: true, note: None, .. } if jobs == ["J141"])
    );
}
