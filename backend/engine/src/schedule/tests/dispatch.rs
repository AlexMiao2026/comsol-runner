#[test]
fn auto_retry_prefers_a_different_available_host_and_respects_an_explicit_target() {
    let mut state = queue(1);
    state.machines.push(machine("mac"));
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().last_failure = Some("win".into());
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "mac");
    state.jobs[0].set.machine = Some("win".into());
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "win");
    state.jobs[0].set.machine = None;
    state.machines[1].online = false;
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "win");
}

#[test]
fn auto_queued_before_a_fixed_pair_prefers_another_host_but_can_run_alone() {
    let mut state = queue(2);
    let mut inputs = Inputs::default();
    for job in &mut state.jobs {
        job.experiment = Some(comsolq_shared::experiment::Experiment::new("FN".into(), 8, 1, 1, None, None, None));
        job.set.cores = Some(1);
        inputs.jobs.entry(job.id.clone()).or_default().cpu.seconds = Some(10.);
    }
    state.jobs[1].set.machine = Some("win".into());
    state.machines.push(machine("mac"));
    state.paused = true;
    assert!(plan_checked(&mut state, &inputs).is_empty());
    state.paused = false;
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0].id, "J1");
    assert_eq!(starts[0].machine, "mac");
    assert_eq!(starts[1].machine, "win");
    assert_eq!(state.next_up[0].machine, "mac");
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J1", 110.), ("J2", 110.)]));

    state.machines[1].online = false;
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].id, "J1");
    assert_eq!(starts[0].machine, "win");
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J1", 110.), ("J2", 120.)]));
}

#[test]
fn automatic_placement_keeps_an_experiment_on_distinct_computers() {
    let mut state = queue(3);
    let mut inputs = Inputs::default();
    for job in &mut state.jobs {
        job.experiment = Some(comsolq_shared::experiment::Experiment::new("FN".into(), 8, 1, 1, None, None, None));
        job.set.cores = Some(1);
        inputs.jobs.entry(job.id.clone()).or_default().cpu.seconds = Some(10.);
    }
    state.jobs[0].set.machine = Some("win".into());
    state.machines.push(machine("mac"));
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0].machine, "win");
    assert_eq!(starts[1].machine, "mac");
    assert_eq!(state.next_up.len(), 2);
    assert!(state.jobs[2].why.contains("already booked"));
    let ends = finish_times(&state, &inputs);
    assert_eq!(ends["J1"], ends["J2"]);
    assert_eq!(ends["J3"], ends["J2"] + 10.);
    running(&mut state.jobs[0]);
    state.machines.pop();
    assert!(plan_checked(&mut state, &inputs).starts.is_empty());
    assert_eq!(finish_times(&state, &inputs)["J2"], 210.);
}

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
fn forecast_matches_dispatch_when_a_smaller_job_fills_a_gap() {
    for (duration, large_start) in [(150., 160.), (90., 100.)] {
        let mut state = queue(4);
        state.now = 0.;
        state.machines[0].core_limit = 8;
        let mut inputs = Inputs::default();
        for (job, end) in state.jobs[..2].iter_mut().zip([10., 100.]) {
            running(job);
            job.start = Some(-10.);
            job.cores = Some(4);
            job.end = Some(end);
            inputs.jobs.entry(job.id.clone()).or_default().cpu.seconds = Some(end + 10.);
        }
        state.jobs[2].set.cores = Some(8);
        state.jobs[3].set.cores = Some(4);
        state.jobs[3].project = "motor-mount".into();
        inputs.jobs.entry("J3".into()).or_default().cpu.seconds = Some(20.);
        inputs.jobs.entry("J4".into()).or_default().cpu.seconds = Some(duration);
        state.jobs.swap(2, 3); // Manual order puts the larger job first.
        let mut live = state.clone();
        let ends = forecast(&state, &inputs);
        assert_eq!(state, live);
        let summary = comsolq_shared::queue::progress::summary(&state, None, Some(&ends));
        let summary = serde_json::to_value(summary).unwrap();
        assert_eq!(summary["etaStatus"], "estimated");
        assert_eq!(summary["estimatedFinishAt"], large_start + 20.);

        let mut starts = Vec::new();
        while live.jobs.iter().any(|job| !job.is_ended()) {
            let decisions = plan_checked(&mut live, &inputs);
            assert!(decisions.preemptions.is_empty());
            for start in decisions.starts {
                let job = live.jobs.iter_mut().find(|job| job.id == start.id).unwrap();
                let seconds = inputs.jobs[&job.id].cpu.seconds.unwrap();
                let end = ends[job.id.as_str()].at;
                assert_eq!((end - seconds, end), (live.now, start.end));
                job.state = JobState::Running;
                job.machine = Some(start.machine);
                job.cores = Some(start.cores);
                job.memory = Some(start.memory);
                job.start = Some(live.now);
                job.end = Some(start.end);
                starts.push((start.id, live.now));
            }
            live.now = live.jobs.iter().filter(|j| j.is_active()).filter_map(|j| j.end).min_by(f64::total_cmp).unwrap();
            for job in &mut live.jobs {
                if job.end == Some(live.now) {
                    job.state = JobState::Done;
                }
            }
        }
        assert_eq!(starts, [("J4".into(), 10.), ("J3".into(), large_start)]);
        assert_eq!(live.now, large_start + 20.);
    }
}

#[test]
fn forecast_compares_cpu_and_gpu_times_for_each_job_with_the_same_booking() {
    let mut state = queue(4);
    let mut inputs = Inputs::default();
    for (job, seconds) in state.jobs.iter_mut().zip([5., 20., 30., 40.]) {
        job.can_use_gpu = true;
        job.set.cores = Some(4);
        let demand = inputs.jobs.entry(job.id.clone()).or_default();
        demand.cpu.seconds = Some(seconds);
        demand.gpu.seconds = Some(10.);
    }
    state.jobs[2].set.gpu = Some(Gpu::On);
    let starts = plan_checked(&mut state.clone(), &inputs).starts;
    assert_eq!(
        starts.iter().map(|start| (start.id.as_str(), start.gpu)).collect::<Vec<_>>(),
        [("J1", false), ("J2", true), ("J4", false)]
    );
    let ends = finish_times(&state, &inputs);
    for start in starts {
        assert_eq!(ends[start.id.as_str()], start.end);
    }
    assert_eq!(ends["J3"], 120.);
}

#[test]
fn forecast_keeps_unknown_reservations_and_skips_held_jobs() {
    let mut state = queue(8);
    state.machines[0].core_limit = 8;
    running(&mut state.jobs[0]);
    state.jobs[0].cores = Some(4);
    state.jobs[0].end = None;
    let mut inputs = Inputs::default();
    for job in &mut state.jobs[..7] {
        job.set.cores = Some(4);
        inputs.jobs.entry(job.id.clone()).or_default().cpu.seconds = Some(20.);
    }
    state.jobs[1].set.cores = Some(8);
    state.jobs[2].paused = true;
    inputs.jobs.get_mut("J4").unwrap().replacing_active = true;
    inputs.cutoff_holds.insert("J5".into(), "J6".into());
    state.jobs[5].priority = Priority::Cutoff;
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J6", 120.), ("J7", 140.)]));
    state.jobs[0].end = Some(110.);
    state.jobs[0].paused = true;
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J6", 120.), ("J7", 140.)]));
    state.jobs[0].paused = false;
    state.jobs[0].state = JobState::Stopping;
    inputs.cutoff_holds.insert("J1".into(), "J6".into());
    state.jobs[5].set.cores = Some(8);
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
        state.jobs[0].in_use = Some(InUse { commit: None, cores: f64::from(used), memory: 12. });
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

#[test]
fn a_flexible_start_can_make_later_work_on_another_computer_provisional() {
    let mut state = queue(6);
    state.now = 0.;
    state.machines.push(machine("other"));
    state.machines.push(machine("small"));
    for room in &mut state.machines {
        room.core_limit = if room.id == "small" { 4 } else { 8 };
    }
    let mut inputs = Inputs::default();
    for (job, (host, end, cores)) in
        state.jobs[..3].iter_mut().zip([("win", 600., 8), ("other", 610., 8), ("small", 610., 4)])
    {
        running(job);
        job.machine = Some(host.into());
        job.start = Some(-10.);
        job.end = Some(end);
        job.cores = Some(cores);
        let estimate = &mut inputs.jobs.entry(job.id.clone()).or_default().cpu;
        estimate.seconds = (host != "win").then_some(end + 10.);
    }
    for (job, (host, seconds, cores)) in
        state.jobs[3..].iter_mut().zip([(None, 100., 8), (Some("other"), 10., 8), (Some("small"), 10., 4)])
    {
        job.set.machine = host.map(String::from);
        job.set.cores = Some(cores);
        inputs.jobs.entry(job.id.clone()).or_default().cpu.seconds = Some(seconds);
    }
    let ends = forecast(&state, &inputs);
    assert_eq!(ends["J4"].at, 700.);
    assert_eq!(ends["J5"].at, 620.);
    assert!(ends["J4"].provisional && ends["J5"].provisional);
    assert!(!ends["J6"].provisional);
    state.jobs[3].set.machine = Some("win".into());
    assert!(!forecast(&state, &inputs)["J5"].provisional);
    state.jobs[3].set.machine = None;
    state.jobs[0].end = Some(630.);
    let ends = forecast(&state, &inputs);
    assert_eq!(ends["J4"].at, 710.);
    assert!(ends["J4"].provisional && ends["J5"].provisional);
    assert!(!ends["J6"].provisional);
}

#[test]
fn distinct_memory_readings_leave_the_last_two_cores_idle() {
    let mut state = queue(512);
    state.machines[0].core_limit = 6;
    let mut inputs = Inputs::default();
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(32.);
    for (i, job) in state.jobs.iter_mut().enumerate() {
        job.set.cores = Some(4);
        let demand = inputs.jobs.entry(job.id.clone()).or_default();
        demand.cpu.seconds = Some(10.);
        demand.cpu.commit_gb = 16. + i as f64 / 512.;
        demand.gpu.gpu_gb = i as f64;
    }
    let ends = forecast(&state, &inputs);
    for (i, job) in state.jobs.iter().enumerate() {
        assert_eq!(ends[job.id.as_str()].at, state.now + (i + 1) as f64 * 10.);
    }
}

#[test]
fn many_distinct_blocked_requests_leave_an_unknown_tail_instead_of_an_invented_eta() {
    let mut state = queue(513);
    state.machines[0].core_limit = 3;
    running(&mut state.jobs[0]);
    state.jobs[0].cores = Some(1);
    state.jobs[0].memory = Some(4);
    state.jobs[0].end = Some(1000.);
    let mut inputs = Inputs::default();
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(16.);
    for (i, job) in state.jobs[1..].iter_mut().enumerate() {
        let demand = inputs.jobs.entry(job.id.clone()).or_default();
        demand.cpu.seconds = Some(1.);
        if i < 256 {
            job.set.cores = Some(1);
            job.set.memory = Some(14);
            demand.cpu.retry_commit_gb = 14. + i as f64 / 256.;
        } else {
            job.set.cores = Some(2);
            job.set.memory = Some(1);
        }
    }
    let ends = forecast(&state, &inputs);
    assert_eq!(ends["J258"].at, 101.);
    assert!(!ends.contains_key("J2"));
    let summary = comsolq_shared::queue::progress::summary(&state, None, Some(&ends));
    assert_eq!(serde_json::to_value(summary).unwrap()["etaStatus"], "unavailable");
}

#[test]
#[ignore = "Measure separately on an idle computer"]
fn measure_large_queue_forecast() {
    // The third sweep leaves two cores idle with distinct memory estimates at every release.
    // Vary durations even within a size so most releases happen at different times.
    for shape in ["uniform", "mixed", "distinct memory"] {
        let mixed = shape == "mixed";
        let mut state = queue(10_000);
        let mut inputs = Inputs::default();
        if mixed {
            state.machines.push(machine("other"));
        } else if shape == "distinct memory" {
            state.machines[0].core_limit = 6;
            inputs.machines.entry("win".into()).or_default().commit_gb = Some(32.);
        }
        for (i, job) in state.jobs.iter_mut().enumerate() {
            let size = if mixed { i % 4 } else { 1 };
            job.set.cores = Some([2, 4, 10, 20][size]);
            job.set.memory = Some([4, 8, 16, 32][size]);
            if mixed && i % 7 == 0 {
                job.set.machine = Some("win".into());
                job.project = "motor-mount".into();
            }
            let demand = inputs.jobs.entry(job.id.clone()).or_default();
            demand.cpu.seconds = Some(60. + (i * 37 % 601) as f64);
            if shape == "distinct memory" {
                demand.cpu.commit_gb = 4. + i as f64 / 10_000.;
                demand.gpu.gpu_gb = i as f64;
            }
        }
        let expected = forecast(&state, &inputs);
        assert_eq!(expected.len(), state.jobs.len());
        let mut samples = Vec::new();
        for _ in 0..15 {
            let start = std::time::Instant::now();
            let ends = forecast(&state, &inputs);
            samples.push(start.elapsed());
            assert_eq!(ends.len(), expected.len());
        }
        samples.sort_unstable();
        eprintln!("Forecast for 10,000 {shape} jobs, 15 samples, median {:?}, max {:?}", samples[7], samples[14]);
    }
}
