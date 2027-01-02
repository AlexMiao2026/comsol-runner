fn cutoff(j: &mut Job, cores: u32) {
    j.priority = Priority::Cutoff;
    j.set.cores = Some(cores);
}

#[test]
fn cutoff_uses_idle_capacity_anywhere_before_preempting_on_a_fixed_host() {
    let mut state = queue(2);
    running(&mut state.jobs[0]);
    cutoff(&mut state.jobs[1], 20);
    state.machines.push(machine("lab"));
    state.machines[1].online = false;
    state.machines.push(machine("mac"));
    let inputs = Inputs::default();
    let chosen = plan_with(&mut state, &inputs);
    assert!(chosen.preemptions.is_empty());
    assert_eq!(chosen.starts[0].machine, "mac");
    state.jobs[1].set.machine = Some("win".into());
    let chosen = plan_with(&mut state, &inputs);
    assert!(chosen.starts.is_empty());
    assert_eq!(chosen.preemptions[0].victims, ["J1"]);
    state.machines[0].paused = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
}

#[test]
fn any_cutoff_protects_higher_priority_then_older_work_across_hosts() {
    let mut state = queue(3);
    state.machines.push(machine("mac"));
    running(&mut state.jobs[0]);
    state.jobs[0].priority = Priority::High;
    running(&mut state.jobs[1]);
    state.jobs[1].machine = Some("mac".into());
    state.jobs[1].priority = Priority::Low;
    cutoff(&mut state.jobs[2], 20);
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().submitted = (25, 1, 0);
    inputs.jobs.entry("J2".into()).or_default().submitted = (20, 2, 0);
    assert_eq!(plan_with(&mut state, &inputs).preemptions[0].victims, ["J2"]);
    state.jobs[0].priority = Priority::Low;
    assert_eq!(plan_with(&mut state, &inputs).preemptions[0].victims, ["J1"]);
    inputs.jobs.get_mut("J2").unwrap().submitted = (25, 2, 0);
    assert_eq!(plan_with(&mut state, &inputs).preemptions[0].victims, ["J2"]);
}

#[test]
fn cutoff_releases_only_as_many_jobs_as_its_memory_booking_needs() {
    let mut state = queue(7);
    let mut inputs = Inputs::default();
    for (i, job) in state.jobs[..6].iter_mut().enumerate() {
        running(job);
        job.cores = Some(1);
        job.memory = Some(8);
        inputs.jobs.entry(job.id.clone()).or_default().submitted = (50 + i as i64, 0, 0);
    }
    cutoff(&mut state.jobs[6], 1);
    // A 52 GB limit leaves 4 GB free. Five 8 GB bookings must yield, but the oldest can stay.
    state.jobs[6].set.memory = Some(44);
    let chosen = plan_with(&mut state, &inputs);
    assert_eq!(chosen.preemptions[0].victims, ["J6", "J5", "J4", "J3", "J2"]);
}

#[test]
fn only_the_required_gpu_run_is_interrupted() {
    let mut state = queue(3);
    running(&mut state.jobs[0]);
    state.jobs[0].priority = Priority::Low;
    running(&mut state.jobs[1]);
    state.jobs[1].gpu = true;
    cutoff(&mut state.jobs[2], 1);
    state.jobs[2].can_use_gpu = true;
    state.jobs[2].set.gpu = Some(Gpu::On);
    let inputs = Inputs::default();
    for cores in [1, 10] {
        state.jobs[2].set.cores = Some(cores);
        let chosen = plan_with(&mut state, &inputs);
        assert!(chosen.starts.is_empty());
        assert_eq!(chosen.preemptions[0].victims, ["J2"]);
    }
    state.jobs[1].priority = Priority::Cutoff;
    assert!(plan_with(&mut state, &inputs).is_empty());
}

#[test]
fn release_lowest_first_then_latest_submission_regardless_of_start_or_reordering() {
    let mut state = queue(4);
    let mut inputs = Inputs::default();
    for (i, job) in state.jobs[..3].iter_mut().enumerate() {
        running(job);
        job.cores = Some(6);
        job.memory = Some(8);
        job.start = Some(75. - i as f64);
        job.order = 3 - i as i64;
        inputs.jobs.entry(job.id.clone()).or_default().submitted = (50 + i as i64, 0, 0);
    }
    state.jobs[0].priority = Priority::Low;
    cutoff(&mut state.jobs[3], 14);
    let chosen = plan_with(&mut state, &inputs);
    assert_eq!(chosen.preemptions[0].victims, ["J1", "J3"]);
    inputs.jobs.get_mut("J3").unwrap().collecting = true;
    assert_eq!(plan_with(&mut state, &inputs).preemptions[0].victims, ["J1", "J2"]);
    state.jobs[1].paused = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
}

#[test]
fn a_paused_or_impossible_cutoff_never_stops_work() {
    let mut state = queue(2);
    running(&mut state.jobs[0]);
    cutoff(&mut state.jobs[1], 20);
    let mut inputs = Inputs::default();
    state.paused = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
    state.paused = false;
    state.jobs[1].paused = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
    state.jobs[1].paused = false;
    state.machines[0].others.cores = 5.;
    assert!(plan_with(&mut state, &inputs).is_empty());
    state.machines[0].others.cores = 0.;
    inputs.probes = 1;
    assert!(plan_with(&mut state, &inputs).is_empty());
    inputs.probes = 0;
    inputs.jobs.entry("J2".into()).or_default().cpu.retry_commit_gb = 16.;
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(15.);
    assert!(plan_with(&mut state, &inputs).is_empty());
    inputs.machines.get_mut("win").unwrap().commit_gb = Some(16.);
    assert_eq!(plan_with(&mut state, &inputs).preemptions[0].victims, ["J1"]);
}

#[test]
fn handover_holds_only_what_is_needed_until_confirmed_then_restarts_in_order() {
    let mut state = queue(5);
    running(&mut state.jobs[0]);
    state.jobs[0].priority = Priority::Low;
    running(&mut state.jobs[1]);
    cutoff(&mut state.jobs[2], 11);
    state.jobs[3].set.cores = Some(2);
    state.jobs[4].set.cores = Some(1);
    state.jobs[4].set.memory = Some(2);
    let mut inputs = Inputs::default();
    let first = plan_with(&mut state, &inputs);
    assert_eq!(first.preemptions[0].victims, ["J1"]);
    assert_eq!(first.starts.len(), 1);
    assert_eq!(first.starts[0].id, "J5");
    inputs.cutoff_holds.insert("J1".into(), "J3".into());
    state.jobs[0].state = JobState::Stopping;
    for _ in 0..3 {
        let pending = plan_with(&mut state, &inputs);
        assert!(pending.preemptions.is_empty());
        assert_eq!(pending.starts, first.starts);
        assert_eq!(next_ids(&state), ["J3", "J4", "J5"]);
    }
    state.jobs[0].state = JobState::Waiting;
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J3");
    assert_eq!(state.jobs[0].why, "Restarts after J3.");
    assert_eq!(next_ids(&state), ["J3", "J4", "J5"]);
    running(&mut state.jobs[2]);
    state.jobs[2].cores = Some(11);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J5");
    state.jobs[2].state = JobState::Done;
    inputs.cutoff_holds.clear();
    let resume = plan_with(&mut state, &inputs);
    assert_eq!(resume.starts.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["J4", "J5", "J1"]);
    assert_eq!((state.jobs[0].priority, state.jobs[0].order), (Priority::Low, 1));
    assert!(state.jobs[0].restart_after.is_none());
}
