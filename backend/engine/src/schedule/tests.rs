use super::*;
use comsolq_shared::queue::{Fixed, Gpu, InUse, JobState, Priority, RunCounts, Step};
use comsolq_shared::settings::{GpuCard, Machine, Usage};

fn machine(id: &str) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        address: None,
        system: "Windows".into(),
        chip: String::new(),
        cores: 24,
        core_limit: 20,
        memory: 64,
        memory_mb: 64 * 1024,
        ram: None,
        cpu_load: None,
        gpu_load: None,
        memory_limit: 52,
        gpu: Some(GpuCard { name: "GPU".into(), memory: 24 }),
        gpu_allowed: true,
        disk: 100.,
        disk_total: 200.,
        disk_keep: 10,
        comsol: "bin".into(),
        version: "6.4".into(),
        folder: String::new(),
        online: true,
        helper: None,
        paused: false,
        last_seen: 100.,
        ours: Usage::default(),
        others: Usage::default(),
        gpu_in_use: false,
    }
}

fn job(n: i64) -> Job {
    Job {
        id: format!("J{n}"),
        batch: None,
        name: "Sweep".into(),
        project: "fan-noise".into(),
        agent: String::new(),
        file: "Sweep.java".into(),
        params: vec![],
        own: vec![],
        state: JobState::Waiting,
        paused: false,
        restart_after: None,
        priority: Priority::Medium,
        order: n,
        keep_model: None,
        set: Fixed::default(),
        machine: None,
        cores: None,
        memory: None,
        gpu: false,
        can_use_gpu: false,
        start: None,
        end: None,
        percent: 0,
        step: Step { word: "Frequency".into(), done: 0, total: None },
        stage: String::new(),
        in_use: None,
        why: String::new(),
        error: String::new(),
        warning: String::new(),
        log: vec![],
        ended_at: None,
        told_at: None,
    }
}

fn queue(count: i64) -> State {
    State { now: 100., machines: vec![machine("win")], jobs: (1..=count).map(job).collect(), ..State::default() }
}

fn running(j: &mut Job) {
    j.state = JobState::Running;
    j.machine = Some("win".into());
    j.cores = Some(8);
    j.memory = Some(16);
    j.start = Some(50.);
    j.end = Some(200.);
}

fn next_ids(state: &State) -> Vec<&str> {
    state.next_up.iter().map(|c| c.id.as_str()).collect()
}

fn finish_times<'a>(state: &'a State, inputs: &Inputs) -> HashMap<&'a str, f64> {
    forecast(state, inputs).into_iter().map(|(id, end)| (id, end.at)).collect()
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

struct Seed(u64);

impl Seed {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(limit)) as u32
    }
}

#[test]
fn ten_thousand_queues_respect_limits_order_and_preview() {
    let mut seed = Seed(0xc053_0123);
    let mut count = 0;
    for case in 0..10_000 {
        let mut state = queue(4 + i64::from(seed.below(9)));
        let mut inputs = Inputs::default();
        state.machines.push(machine("mac"));
        state.machines[1].gpu = None;
        state.machines[1].system = "macOS".into();
        for m in &mut state.machines {
            m.core_limit = 2 + seed.below(23);
            m.memory_limit = 4 + seed.below(61);
            m.others = Usage { cores: f64::from(seed.below(10)), memory: f64::from(seed.below(25)) };
            m.gpu_allowed = seed.below(3) != 0;
            m.paused = seed.below(10) == 0;
            m.online = seed.below(12) != 0;
        }
        for j in &mut state.jobs {
            j.can_use_gpu = seed.below(2) == 0;
            j.set.gpu = match seed.below(6) {
                0 => Some(Gpu::On),
                1 => Some(Gpu::Off),
                _ => None,
            };
            j.priority = [Priority::Cutoff, Priority::High, Priority::Medium, Priority::Low][seed.below(4) as usize];
            j.paused = seed.below(8) == 0;
            j.set.machine = match seed.below(5) {
                0 => Some("mac".into()),
                1 => Some("win".into()),
                _ => None,
            };
            j.set.cores = (seed.below(2) == 0).then(|| 1 + seed.below(16));
            j.set.memory = (seed.below(2) == 0).then(|| 1 + seed.below(38));
            let demand = inputs.jobs.entry(j.id.clone()).or_default();
            demand.cpu.seconds = Some(f64::from(1 + seed.below(900)));
            demand.gpu.seconds = Some(f64::from(1 + seed.below(900)));
        }
        let mut earlier = state.clone();
        earlier.jobs.sort_by_key(|j| (j.priority, j.order));
        earlier.jobs.truncate(1 + seed.below(earlier.jobs.len() as u32 - 1) as usize);
        let earlier_starts = plan_with(&mut earlier, &inputs).starts;
        let due = plan_with(&mut state, &inputs).starts;
        assert!(due.starts_with(&earlier_starts), "later jobs changed earlier starts in {case}");
        assert!(state.jobs.iter().all(Job::is_waiting), "preview started a job in {case}");
        assert_eq!(state.next_up.len(), due.len(), "idle queue {case}");
        for (candidate, start) in state.next_up.iter().zip(&due) {
            assert_eq!(
                (&candidate.id, &candidate.machine, candidate.cores, candidate.memory, candidate.gpu),
                (&start.id, &start.machine, start.cores, start.memory, start.gpu),
                "idle queue {case}"
            );
        }
        for j in &earlier.jobs {
            assert_eq!(state.jobs.iter().find(|other| other.id == j.id), Some(j), "delayed in {case}");
        }
        for chosen in &due {
            let j = state.jobs.iter().find(|j| j.id == chosen.id).unwrap();
            assert_eq!((j.machine.as_ref(), j.start, j.end), (None, None, None));
            count += 1;
            let m = state.machine(&chosen.machine).unwrap();
            assert!(!j.paused && !m.paused && m.online);
            assert!(j.set.machine.as_ref().is_none_or(|id| *id == m.id));
            assert!(j.set.cores.is_none_or(|n| n == chosen.cores));
            assert!(j.set.memory.is_none_or(|n| n == chosen.memory));
            assert!(j.set.gpu.is_none_or(|g| (g == Gpu::On) == chosen.gpu));
            assert!(!chosen.gpu || (j.can_use_gpu && m.gpu_allowed && m.gpu.is_some()));
        }
        for m in &state.machines {
            let mut used = (0, 0, 0);
            for start in due.iter().filter(|s| s.machine == m.id) {
                used.0 += start.cores;
                used.1 += start.memory;
                used.2 += u32::from(start.gpu);
            }
            assert!(used.0 <= m.core_limit && f64::from(used.0) + m.others.cores <= f64::from(m.cores), "cores {case}");
            assert!(
                used.1 <= m.memory_limit && f64::from(used.1) + m.others.memory <= f64::from(m.memory),
                "RAM {case}"
            );
            assert!(used.2 <= 1, "GPU {case}");
        }
    }
    assert!(count > 20_000, "only {count} placements");
}
