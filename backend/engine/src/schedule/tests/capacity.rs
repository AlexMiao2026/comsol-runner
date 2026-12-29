#[test]
fn live_load_counts_once_and_low_free_memory_blocks_starts() {
    let mut state = queue(2);
    running(&mut state.jobs[0]);
    state.jobs[0].in_use = Some(InUse { cores: 5., memory: 27.2 });
    state.machines[0].ours = Usage { cores: 5., memory: 27.2 };
    state.machines[0].others = Usage { cores: 9., memory: 10. };
    state.jobs[1].set.memory = Some(24);
    let starts = plan_with(&mut state, &Inputs::default()).starts;
    assert_eq!(starts[0].cores, 7);
    state.jobs[1].set.memory = Some(25);
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    state.machines[0].others.memory = 31.;
    state.jobs[1].set.memory = Some(1);
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    assert!(state.jobs[1].why.contains("10%"));
    state.machines[0].ours.memory = 10.;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty(), "the per-run sample already shows the rise");
    state.jobs[0].in_use.as_mut().unwrap().memory = 10.;
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts.len(), 1);
}

#[test]
fn gpu_and_windows_commit_room_are_separate_from_ram() {
    let mut state = queue(2);
    for j in &mut state.jobs {
        j.can_use_gpu = true;
        j.set.gpu = Some(Gpu::On);
        j.set.cores = Some(4);
    }
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().gpu.gpu_gb = 13.;
    inputs.jobs.entry("J1".into()).or_default().gpu.extra_reserved_gb = 12.;
    inputs.machines.insert("win".into(), Limits { gpu_gb: Some(12.), commit_gb: Some(28.) });
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
    assert!(state.jobs[0].start.is_none());
    inputs.machines.get_mut("win").unwrap().gpu_gb = Some(13.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J1");
    assert_eq!(state.jobs[1].start, None);
    inputs.machines.get_mut("win").unwrap().commit_gb = Some(27.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
    assert_eq!(next_ids(&state), ["J2"]);
    assert!(state.jobs[0].why.contains("reserve"));
    state.machines[0].gpu_allowed = false;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
}

#[test]
fn a_fixed_booking_respects_the_script_minimum_and_observed_need() {
    let mut state = queue(1);
    state.jobs[0].set.memory = Some(4);
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().minimum = 24;
    for guess in [16, 40] {
        inputs.jobs.get_mut("J1").unwrap().cpu.gb = guess;
        let start = plan_with(&mut state, &inputs).starts.remove(0);
        assert_eq!(start.memory, 24);
        assert!(start.memory_from.contains("script"));
    }
    state.machines[0].memory_limit = 23;
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
    state.machines[0].memory_limit = 52;
    state.jobs[0].set.memory = Some(26);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].memory, 26);
    inputs.jobs.get_mut("J1").unwrap().cpu.solver(30.);
    let start = plan_with(&mut state, &inputs).starts.remove(0);
    assert_eq!(start.memory, 39);
    assert!(start.memory_from.contains("solver"));
}

#[test]
fn only_an_estimate_can_be_cut_to_fit() {
    let mut state = queue(1);
    let mut mac = machine("mac");
    mac.system = "macOS".into();
    mac.memory_limit = 36;
    state.machines.insert(0, mac);
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().cpu.gb = 200;
    let start = plan_with(&mut state, &inputs).starts.remove(0);
    assert_eq!((start.machine.as_str(), start.memory), ("win", 52));
    state.jobs[0].set.memory = Some(60);
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
    state.jobs[0].set.memory = Some(5);
    inputs.jobs.get_mut("J1").unwrap().cpu.solver(50.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].memory, 52);
    inputs.jobs.get_mut("J1").unwrap().cpu.solver(62.);
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
}

#[test]
fn replay_needs_an_explicit_link_and_production_needs_comsol() {
    let mut state = queue(1);
    state.machines[0].comsol.clear();
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    let mut remote = machine("mac");
    remote.address = Some("mac".into());
    state.machines.push(remote);
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts[0].machine, "mac");
    let mut inputs = Inputs { replay: true, ..Inputs::default() };
    assert_eq!(plan_with(&mut state, &inputs).starts[0].machine, "win");
    state.machines[0].disk = 9.;
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
    inputs.replay_helpers.insert("mac".into());
    assert_eq!(plan_with(&mut state, &inputs).starts[0].machine, "mac");
    state.machines[1].online = false;
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
}

#[test]
fn all_three_hosts_compete_and_remote_activity_does_not_block_local_probes() {
    let mut state = queue(3);
    for id in ["mac", "lab"] {
        let mut m = machine(id);
        m.address = Some(id.into());
        state.machines.push(m);
    }
    for (job, id) in state.jobs.iter_mut().zip(["mac", "lab", "win"]) {
        job.set.machine = Some(id.into());
    }
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts.len(), 3);
    running(&mut state.jobs[0]);
    state.jobs[0].machine = Some("mac".into());
    state.machines[1].online = false;
    running(&mut state.jobs[1]);
    state.jobs[1].machine = Some("lab".into());
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts[0].machine, "win");
    assert!(probe_fits(&state, &Inputs::default(), 1));
    state.jobs[0].state = JobState::Done;
    assert!(probe_fits(&state, &Inputs::default(), 1));
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts[0].machine, "win");
}
