#[test]
fn physical_load_only_blocks_new_jobs_above_hold() {
    let mut state = queue(2);
    running(&mut state.jobs[0]);
    state.jobs[0].in_use = Some(InUse { commit: None, cores: 5., memory: 27.2 });
    state.machines[0].ours = Usage { cores: 5., memory: 27.2 };
    state.machines[0].others = Usage { cores: 9., memory: 10. };
    state.jobs[1].set.memory = Some(24);
    let starts = plan_with(&mut state, &Inputs::default()).starts;
    assert_eq!(starts[0].cores, 7);
    state.jobs[1].set.memory = Some(36);
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts.len(), 1);
    state.jobs[1].set.memory = Some(37);
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    state.machines[0].others.memory = 31.;
    state.jobs[1].set.memory = Some(1);
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    assert!(state.jobs[1].why.contains("Hold"));
    state.machines[0].ours.memory = 10.;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty(), "the per-run sample already shows the rise");
    state.jobs[0].in_use.as_mut().unwrap().memory = 10.;
    assert_eq!(plan_with(&mut state, &Inputs::default()).starts.len(), 1);
    state.machines[0].others.memory = 60.;
    assert!(plan_with(&mut state, &Inputs::default()).starts.is_empty());
    assert_eq!(
        state.jobs[1].holds[0].reason,
        comsolq_shared::queue::HoldReason::Pressure { required: 6.4, available: 0. }
    );
}

#[test]
fn each_machine_spends_only_launch_bookings_until_exit() {
    use comsolq_shared::settings::{Commit, Pressure, Ram};
    for budget in [50, 64, 65, 70, 96] {
        let mut state = queue(5);
        state.machines.push(machine("other"));
        let host = &mut state.machines[0];
        host.memory_limit = budget;
        host.others.memory = 25.;
        host.ram = Some(Ram { at_ms: 100000, used_mb: 40 * 1024, total_mb: 64 * 1024, pressure: Pressure::Normal });
        host.commit = Some(Commit { at_ms: 100000, free_mb: 1, limit_mb: 64000, pressure: Pressure::Stop });
        for (j, (booked, used)) in state.jobs.iter_mut().zip([(8, 9.), (12, 6.)]) {
            running(j);
            j.memory = Some(booked);
            j.in_use = Some(InUse { cores: 1., memory: used, commit: Some(40.) });
        }
        state.jobs[0].paused = true;
        state.jobs[1].state = JobState::Stopping;
        running(&mut state.jobs[2]);
        state.jobs[2].machine = Some("other".into());
        for (j, request) in state.jobs[3..].iter_mut().zip([budget - 20, 1]) {
            j.set.machine = Some("win".into());
            j.set.cores = Some(1);
            j.set.memory = Some(request);
        }
        let mut inputs = Inputs::default();
        inputs.machines.insert("win".into(), Limits { commit_gb: Some(0.), ..Default::default() });
        for job in &state.jobs {
            inputs.jobs.entry(job.id.clone()).or_default().cpu.commit_gb = 90.;
        }
        assert_eq!(state.machines[0].booked_memory(&state.jobs), 20);
        let starts = plan_checked(&mut state, &inputs).starts;
        assert_eq!(starts.iter().map(|s| s.memory).collect::<Vec<_>>(), [budget - 20]);
        assert_eq!(
            state.jobs[4].holds[0].reason,
            comsolq_shared::queue::HoldReason::Memory { required: 1, available: 0 }
        );
        let ends = finish_times(&state, &inputs);
        assert!(ends["J4"] < ends["J5"]);
        state.jobs[1].state = JobState::Stopped;
        assert_eq!(state.machines[0].booked_memory(&state.jobs), 8);
        assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 2);
    }
}

#[test]
fn explicit_overbooking_allows_staggered_peaks_and_still_checks_actual_ram() {
    let mut state = queue(3);
    state.machines[0].memory_limit = 70;
    state.machines[0].others.memory = 30.;
    for (job, gb) in state.jobs.iter_mut().zip([35, 35, 1]) {
        job.set.memory = Some(gb);
        job.set.cores = Some(1);
    }
    let mut inputs = Inputs::default();
    inputs.machines.insert("win".into(), Limits { commit_gb: Some(40.), ..Default::default() });
    for id in ["J1", "J2"] {
        inputs.jobs.entry(id.into()).or_default().cpu.commit_gb = 25.;
    }
    let starts = plan_with(&mut state, &inputs).starts;
    assert_eq!(starts.iter().map(|s| s.memory).collect::<Vec<_>>(), [35, 35]);
    running(&mut state.jobs[0]);
    state.jobs[0].memory = Some(35);
    state.jobs[0].in_use = Some(InUse { cores: 1., memory: 8., commit: Some(12.) });
    assert_eq!(plan_with(&mut state, &inputs).starts[0].memory, 35);
    state.machines[0].thresholds.memory_hold_percent = 60;
    state.machines[0].others.memory = 31.;
    assert!(plan_with(&mut state, &inputs).starts.is_empty());
    assert!(state.jobs[1].why.contains("Hold"));
}

#[test]
fn gpu_and_verified_retry_headroom_are_separate_from_ram() {
    let mut state = queue(2);
    for j in &mut state.jobs {
        j.can_use_gpu = true;
        j.set.gpu = Some(Gpu::On);
        j.set.cores = Some(4);
    }
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J1".into()).or_default().gpu.gpu_gb = 13.;
    inputs.jobs.entry("J1".into()).or_default().gpu.retry_commit_gb = 28.;
    inputs.machines.insert("win".into(), Limits { gpu_gb: Some(12.), commit_gb: Some(28.), ..Default::default() });
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
    assert!(state.jobs[0].start.is_none());
    assert_eq!(
        state.jobs[0].holds[0].reason,
        comsolq_shared::queue::HoldReason::GpuMemory { required: 13., available: 12. }
    );
    inputs.machines.get_mut("win").unwrap().gpu_gb = Some(13.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J1");
    assert_eq!(state.jobs[1].start, None);
    inputs.machines.get_mut("win").unwrap().commit_gb = Some(27.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].id, "J2");
    assert_eq!(next_ids(&state), ["J2"]);
    assert!(state.jobs[0].why.contains("Commit"));
    assert_eq!(
        state.jobs[0].holds[0].reason,
        comsolq_shared::queue::HoldReason::Commit { required: 28., available: 27. }
    );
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
    inputs.jobs.get_mut("J1").unwrap().cpu.observed_ram(30.);
    let start = plan_with(&mut state, &inputs).starts.remove(0);
    assert_eq!(start.memory, 39);
    assert!(start.memory_from.contains("RAM"));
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
    inputs.jobs.get_mut("J1").unwrap().cpu.observed_ram(50.);
    assert_eq!(plan_with(&mut state, &inputs).starts[0].memory, 52);
    inputs.jobs.get_mut("J1").unwrap().cpu.observed_ram(62.);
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

#[test]
fn capacity_holds_are_stable_across_machine_and_watch_order() {
    use comsolq_shared::queue::watch::{Status, changes};
    use serde_json::json;

    let mut state = queue(1);
    let mut offline = machine("mac");
    offline.online = false;
    offline.disk = 0.;
    state.machines.push(offline);
    state.jobs[0].set.memory = Some(56);
    let inputs = Inputs::default();
    assert!(plan_with(&mut state, &inputs).is_empty());
    let job = &state.jobs[0];
    assert_eq!(job.why, "The memory limit on win is 52 GB.");
    let status = json!(Status::of(&state, job));
    assert_eq!(
        status["holds"],
        json!([
            {"machine":"win","gpu":false,"reason":"memoryLimit","required":56,"available":52,"limit":52},
            {"machine":"mac","gpu":false,"reason":"offline"}
        ])
    );
    let replay: Status = serde_json::from_value(status.clone()).unwrap();
    assert_eq!(json!(replay), status);

    let old = state.clone();
    state.machines.reverse();
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[0], old.jobs[0]);
    state.jobs[0].holds.reverse();
    assert!(changes(Some(&old), &state, None).changed.is_empty());
    state.machines[1].others.memory = 16.;
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert!(changes(Some(&old), &state, None).changed.is_empty(), "a new reading alone is not an event");

    state.jobs[0].set.machine = Some("mac".into());
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[0].why, "mac is offline.");
    assert_eq!(state.jobs[0].holds, old.jobs[0].holds[1..]);
    assert_eq!(changes(Some(&old), &state, None).changed, [0]);
    state.machines.reverse();
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[0].holds, old.jobs[0].holds[1..]);
    state.paused = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert!(state.jobs[0].holds.is_empty());
}

#[test]
fn a_busy_gpu_and_cpu_shortage_keep_both_causes_until_fallback_fits() {
    use serde_json::json;

    let mut state = queue(2);
    running(&mut state.jobs[0]);
    state.jobs[0].gpu = true;
    state.jobs[1].can_use_gpu = true;
    state.jobs[1].set.cores = Some(13);
    let inputs = Inputs::default();
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[1].why, "Waiting for the GPU on win.");
    let holds = json!(state.jobs[1].holds);
    assert_eq!(
        holds,
        json!([
            {"machine":"win","gpu":true,"reason":"gpuBusy","required":1,"available":0,"blockingJob":"J1"},
            {"machine":"win","gpu":false,"reason":"cores","required":13,"available":12}
        ])
    );
    state.jobs[1].set.cores = Some(12);
    let starts = plan_with(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 1);
    assert!(!starts[0].gpu);
    assert!(state.jobs[1].holds.is_empty());
    state.jobs[1].set.gpu = Some(Gpu::On);
    state.jobs[0].gpu = false;
    state.machines[0].gpu_in_use = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(
        json!(state.jobs[1].holds),
        json!([
            {"machine":"win","gpu":true,"reason":"gpuBusy","required":1,"available":0}
        ])
    );
    state.jobs[1].set.gpu = Some(Gpu::Off);
    state.jobs[1].set.cores = Some(13);
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(json!(state.jobs[1].holds), json!([holds[1]]));
}

#[test]
fn machine_limits_and_current_contention_report_different_holds() {
    use comsolq_shared::queue::HoldReason;
    let mut state = queue(2);
    running(&mut state.jobs[0]);
    let inputs = Inputs::default();
    state.jobs[1].set.memory = Some(56);
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[1].holds[0].reason, HoldReason::MemoryLimit { required: 56, available: 36, limit: 52 });
    assert_eq!(state.jobs[1].holds[0].detail(&state), "win · CPU needs 56 GB of memory. Limit 52 GB, 36 GB available.");
    state.jobs[1].set.memory = Some(48);
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[1].why, "Waiting for memory on win.");
    assert_eq!(state.jobs[1].holds[0].reason, HoldReason::Memory { required: 48, available: 36 });
    state.jobs[1].set.cores = Some(22);
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[1].why, "The core limit on win is 20.");
    assert_eq!(state.jobs[1].holds[0].reason, HoldReason::CoreLimit { required: 22, available: 12, limit: 20 });
}

#[test]
fn zero_gpu_capacity_is_not_evidence_of_a_busy_gpu() {
    use comsolq_shared::queue::HoldReason;
    let mut state = queue(1);
    state.jobs[0].can_use_gpu = true;
    state.jobs[0].set.gpu = Some(Gpu::On);
    let mut inputs = Inputs::default();
    inputs.machines.entry("win".into()).or_default().gpu_gb = Some(0.);
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[0].holds[0].reason, HoldReason::GpuUnavailable);
    assert!(state.jobs[0].why.contains("GPU is unavailable"));
    state.machines[0].gpu_in_use = true;
    assert!(plan_with(&mut state, &inputs).is_empty());
    assert_eq!(state.jobs[0].holds[0].reason, HoldReason::GpuBusy { required: 1, available: 0 });
    assert!(state.jobs[0].holds[0].blocking_job.is_none());
}

#[test]
fn replay_capacity_depends_on_bookings_even_with_large_windows_commit_peaks() {
    let mut state = queue(28);
    state.machines[0].memory_limit = 36;
    let mut inputs = Inputs::default();
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(64.);
    for j in &mut state.jobs {
        j.set.memory = Some(4);
        j.set.cores = Some(1);
        let estimate = &mut inputs.jobs.entry(j.id.clone()).or_default().cpu;
        estimate.commit_gb = 6675. / 1024. * 1.3;
        estimate.seconds = Some(177.629);
    }
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 9);
    assert!(starts.iter().all(|s| s.memory == 4));
    let ends = forecast(&state, &inputs);
    assert_eq!(ends.len(), 28);
    assert!((ends["J28"].at - state.now - 4. * 177.629).abs() < 1e-6);
    // The old 9 GiB bookings could fit only four on the same 36 GiB machine.
    for j in &mut state.jobs {
        j.set.memory = Some(9);
    }
    assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 4);
    assert!((forecast(&state, &inputs)["J28"].at - state.now - 7. * 177.629).abs() < 1e-6);
    for j in &mut state.jobs {
        j.set.memory = Some(4);
    }
    for j in &mut state.jobs[..6] {
        running(j);
        j.cores = Some(1);
        j.memory = Some(4);
        j.in_use = Some(InUse { cores: 1., memory: 1.7, commit: Some(6.5) });
    }
    assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 3);
    inputs.machines.get_mut("win").unwrap().commit_gb = Some(1.);
    assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 3);
    state.machines[0].system = "macOS".into();
    inputs.machines.get_mut("win").unwrap().commit_gb = None;
    assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 3);
}
