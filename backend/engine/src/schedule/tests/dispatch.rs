#[test]
fn a_live_sibling_can_replace_a_default_but_other_files_cannot() {
    let mut state = queue(4);
    state.machines[0].core_limit = 8;
    running(&mut state.jobs[0]);
    let mut inputs = Inputs::default();
    for j in &mut state.jobs {
        j.batch = Some("J5".into());
        j.set.cores = Some(8);
        inputs.jobs.insert(j.id.clone(), Demand::default());
    }
    state.jobs[2].file = "Other.java".into();
    assert!(forecast(&state, &inputs)["J2"].provisional);
    state.jobs[0].percent = 33;
    let ends = forecast(&state, &inputs);
    assert!(!ends["J2"].provisional);
    assert_eq!(ends["J2"].at, 350.);
    assert!(ends["J3"].provisional);
    assert!(ends["J4"].provisional);
    assert_eq!(ends["J4"].at - ends["J3"].at, 150.);
}

#[test]
fn forecast_shares_capacity_across_projects_without_changing_the_queue() {
    let mut state = queue(5);
    state.machines[0].core_limit = 8;
    running(&mut state.jobs[0]);
    state.jobs[0].project = "motor-mount".into();
    let mut inputs = Inputs::default();
    for job in &mut state.jobs[1..] {
        job.set.cores = Some(4);
        let mut demand = Demand::default();
        demand.cpu.seconds = Some(20.);
        inputs.jobs.insert(job.id.clone(), demand);
    }
    state.jobs[3].priority = Priority::High;
    state.jobs[4].paused = true;
    let before = state.clone();
    let ends = finish_times(&state, &inputs);
    assert_eq!(ends, HashMap::from([("J1", 200.), ("J2", 220.), ("J3", 240.), ("J4", 220.)]));
    assert_eq!(state, before);
    let project = Some("fan-noise");
    let progress = |s: &State| {
        let times = forecast(s, &inputs);
        serde_json::json!(comsolq_shared::queue::progress::summary(s, project, Some(&times)))
    };
    assert_eq!(progress(&state)["etaStatus"], "unavailable");
    state.jobs[4].paused = false;
    let summary = progress(&state);
    assert_eq!(summary["remainingSeconds"], 140);
    assert_eq!(summary["estimatedFinishAt"], 240.);
    state.machines[0].online = false;
    assert!(forecast(&state, &inputs).is_empty());
}

#[test]
fn a_free_machine_can_start_while_the_other_is_reserved() {
    let mut state = queue(3);
    state.machines[0].core_limit = 8;
    state.machines.push(machine("other"));
    running(&mut state.jobs[0]);
    state.jobs[1].set.machine = Some("win".into());
    let mut inputs = Inputs::default();
    for job in &state.jobs[1..] {
        let mut demand = Demand::default();
        demand.cpu.seconds = Some(10.);
        inputs.jobs.insert(job.id.clone(), demand);
    }
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J1", 200.), ("J2", 210.), ("J3", 110.)]));
    state.paused = true;
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J1", 200.)]));
}

#[test]
fn one_group_fits_twelve_cores_while_dispatch_fills_the_live_gap() {
    let mut state = queue(6);
    state.machines[0].core_limit = 12;
    running(&mut state.jobs[0]);
    for (job, cores) in state.jobs[1..].iter_mut().zip([10, 8, 4, 2, 1]) {
        job.set.cores = Some(cores);
    }
    state.jobs[2].order = 1;
    state.jobs[5].priority = Priority::Low;
    state.jobs[5].order = 0;
    let history = RunCounts { done: 21, failed: 3, stopped: 1 };
    state.run_counts = Some(history);
    let inputs = Inputs::default();
    for (used, started) in [(12, None), (11, Some("J6")), (10, Some("J5")), (8, Some("J4"))] {
        state.jobs[0].in_use = Some(InUse { cores: f64::from(used), memory: 12. });
        let decisions = plan_with(&mut state, &inputs);
        assert_eq!(decisions.starts.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), started.as_slice());
        assert!(decisions.preemptions.is_empty());
        assert_eq!(next_ids(&state), ["J3", "J4"]);
        assert_eq!(state.next_up.iter().map(|c| c.cores).collect::<Vec<_>>(), [8, 4]);
        assert_eq!(state.jobs[1].order, 2);
        assert_eq!(state.jobs[1].why, "Waiting for cores on win.");
        assert_eq!(state.jobs.iter().filter(|j| j.is_waiting()).count(), 5);
        assert_eq!(state.run_counts, Some(history));
    }
    state.jobs[0].state = JobState::Done;
    state.jobs[2].state = JobState::Done;
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
    assert_eq!(next_ids(&state), ["J2", "J5"]);
}

#[test]
fn next_up_uses_priority_and_manual_order_even_during_handover() {
    let mut state = queue(6);
    for job in &mut state.jobs {
        job.set.memory = Some(4);
        job.set.cores = Some(4);
    }
    state.jobs[0].priority = Priority::Low;
    state.jobs[2].priority = Priority::High;
    cutoff(&mut state.jobs[3], 4);
    cutoff(&mut state.jobs[4], 4);
    state.jobs[4].order = 1;
    let mut inputs = Inputs::default();
    inputs.cutoff_holds.insert("J6".into(), "J4".into());
    let decisions = plan_with(&mut state, &inputs);
    assert_eq!(next_ids(&state), ["J5", "J4", "J3", "J2", "J1"]);
    assert_eq!(decisions.starts[0].id, "J4");
    assert_eq!(state.jobs[5].restart_after.as_deref(), Some("J4"));
}

#[test]
fn next_up_spends_ram_and_gpu_once_per_eligible_computer() {
    let mut state = queue(6);
    state.machines.push(machine("mac"));
    for m in &mut state.machines {
        m.memory_limit = 20;
    }
    running(&mut state.jobs[0]);
    state.jobs[0].gpu = true;
    state.machines[0].gpu_in_use = true;
    for job in &mut state.jobs[1..4] {
        job.can_use_gpu = true;
        job.set.gpu = Some(Gpu::On);
        job.set.cores = Some(2);
        job.set.memory = Some(10);
    }
    state.jobs[1].set.machine = Some("win".into());
    state.jobs[4].set.memory = Some(11);
    state.jobs[5].set.memory = Some(10);
    let inputs = Inputs::default();
    let preview = plan_with(&mut state.clone(), &inputs).starts;
    let starts = plan_with(&mut state, &inputs).starts;
    assert_eq!(starts, preview);
    assert_eq!(
        starts.iter().map(|s| (s.id.as_str(), s.machine.as_str())).collect::<Vec<_>>(),
        [("J3", "mac"), ("J6", "mac")]
    );
    assert_eq!(next_ids(&state), ["J2", "J3", "J6"]);
    assert_eq!(
        state.next_up.iter().map(|c| (c.machine.as_str(), c.memory, c.gpu)).collect::<Vec<_>>(),
        [("win", 10, true), ("mac", 10, true), ("win", 10, false)]
    );
    state.machines[0].paused = true;
    plan_with(&mut state, &inputs);
    assert_eq!(next_ids(&state), ["J3", "J6"]);
    state.machines[1].online = false;
    plan_with(&mut state, &inputs);
    assert!(state.next_up.is_empty());
}

#[test]
fn checked_queue_omits_blocked_and_unchecked_jobs_and_clears_stale_candidates() {
    let mut state = queue(6);
    let mut inputs = Inputs { probes: 1, ..Inputs::default() };
    for job in &state.jobs[1..] {
        inputs.jobs.entry(job.id.clone()).or_default();
    }
    state.jobs[1].paused = true;
    inputs.jobs.get_mut("J3").unwrap().measuring = true;
    inputs.jobs.get_mut("J4").unwrap().replacing_active = true;
    inputs.cutoff_holds.insert("J5".into(), "J6".into());
    cutoff(&mut state.jobs[5], 8);
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].id, "J6");
    assert_eq!(next_ids(&state), ["J6"]);
    assert_eq!(state.jobs[0], job(1));
    let mut wire = serde_json::to_value(&state).unwrap();
    assert_eq!(wire["nextUp"], serde_json::json!([{"id":"J6","machine":"win","cores":8,"memory":16,"gpu":false}]));
    wire.as_object_mut().unwrap().remove("nextUp");
    assert!(serde_json::from_value::<State>(wire).unwrap().next_up.is_empty());
    inputs.jobs.clear();
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.next_up.is_empty());
}

#[test]
fn skip_a_blocked_job_then_try_the_same_tier_before_a_lower_tier() {
    let mut state = queue(4);
    running(&mut state.jobs[0]);
    state.jobs[1].set.cores = Some(20);
    state.jobs[2].set.cores = Some(4);
    state.jobs[3].priority = Priority::Low;
    state.jobs[3].order = 0;
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J3".into()).or_default().cpu.seconds = Some(5000.);
    let starts = plan_with(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 2);
    assert_eq!((&*starts[0].id, starts[0].cores), ("J3", 4));
    assert_eq!((&*starts[1].id, starts[1].cores), ("J4", 8));
    for job in &state.jobs[1..] {
        assert!(job.is_waiting());
        assert_eq!((job.machine.as_ref(), job.start, job.end, job.cores, job.memory), (None, None, None, None, None));
    }
    assert_eq!(state.jobs[1].order, 2);
    state.jobs[0].state = JobState::Done;
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
}

#[test]
fn no_new_start_on_hold_and_no_capacity_from_a_frozen_run() {
    let mut state = queue(3);
    running(&mut state.jobs[0]);
    state.jobs[0].paused = true;
    state.jobs[1].set.cores = Some(13);
    state.jobs[2].paused = true;
    state.jobs[2].why = "Check the mesh.".into();
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    assert_eq!(state.jobs[1].start, None);
    assert_eq!(state.jobs[2].why, "Check the mesh.");
    assert!(state.jobs[2].machine.is_none());
    state.paused = true;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    assert!(state.next_up.is_empty());
    assert!(state.jobs[1].start.is_none());
    assert_eq!(state.jobs[0].start, Some(50.));
    state.paused = false;
    state.jobs[0].state = JobState::Stopping;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    state.jobs[0].state = JobState::Stopped;
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts.len(), 1);
}
