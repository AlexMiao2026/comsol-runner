fn python_queue(count: i64) -> (State, Inputs) {
    let mut state = queue(count);
    let mut inputs = Inputs::default();
    state.machines[0].comsol.clear();
    state.python_environments.insert(
        "win".into(),
        vec![PythonEnvironment { name: "default".into(), version: "3.13".into(), ..Default::default() }],
    );
    for j in &mut state.jobs {
        j.file = "sample.py".into();
        let demand = inputs.jobs.entry(j.id.clone()).or_default();
        demand.python = Some(PythonJob::default());
        demand.cpu.gb = 1;
        demand.cpu.seconds = Some(15.);
    }
    (state, inputs)
}

#[test]
fn python_waits_for_the_first_report_then_obeys_the_registered_environments() {
    let (mut state, inputs) = python_queue(1);
    let registered = state.python_environments.remove("win").unwrap();
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.jobs[0].why.contains("Waiting for the Python environment report"));
    assert!(forecast(&state, &inputs).is_empty());
    state.python_environments.insert("win".into(), vec![]);
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.jobs[0].why.contains("not registered"));
    state.python_environments.insert("win".into(), registered);
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].id, "J1");
}

#[test]
fn python_and_comsol_check_their_own_runtime_before_booking_or_forecasting() {
    use comsolq_shared::queue::HoldReason;

    let (mut state, mut inputs) = python_queue(4);
    state.jobs[0].file = "Sweep.java".into();
    inputs.jobs.get_mut("J1").unwrap().python = None;
    inputs.jobs.get_mut("J2").unwrap().python.as_mut().unwrap().environment = "science".into();
    inputs.jobs.get_mut("J3").unwrap().python.as_mut().unwrap().requires.push("numpy".into());
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].id.as_str(), starts[0].cores, starts[0].memory, starts[0].gpu), ("J4", 1, 1, false));
    assert_eq!(next_ids(&state), ["J4"]);
    assert_eq!(finish_times(&state, &inputs), HashMap::from([("J4", 115.)]));
    assert_eq!(state.jobs[0].holds[0].reason, HoldReason::NoComsol);
    assert!(state.jobs[1].why.contains("science"));
    assert!(state.jobs[2].holds[0].detail(&state).contains("numpy"));
    assert!(!probe_fits(&state, &inputs, 1));

    state.python_environments.get_mut("win").unwrap()[0].error = Some("Probe failed.".into());
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.jobs[3].why.contains("Probe failed."));
    assert!(forecast(&state, &inputs).is_empty());
    state.machines[0].comsol = "bin".into();
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].id, "J1");
}

#[test]
fn python_auto_prefers_free_capacity_and_never_bypasses_a_pin_or_a_required_package() {
    let (mut state, mut inputs) = python_queue(1);
    state.machines.push(machine("mac"));
    state.machines[0].others.cores = 19.;
    state.python_environments.insert("mac".into(), state.python_environments["win"].clone());
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "mac");
    state.machines[1].disk = 1.;
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "win");
    state.machines[1].disk = 100.;
    inputs.jobs.get_mut("J1").unwrap().python.as_mut().unwrap().requires.push("numpy".into());
    state.python_environments.get_mut("win").unwrap()[0].packages.insert("numpy".into(), "2".into());
    assert_eq!(plan_checked(&mut state, &inputs).starts[0].machine, "win");
    state.jobs[0].set.machine = Some("mac".into());
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.jobs[0].why.contains("numpy"));
    assert!(forecast(&state, &inputs).is_empty());
}

#[test]
fn python_shares_cpu_memory_and_priority_order_with_running_work() {
    let (mut state, mut inputs) = python_queue(3);
    running(&mut state.jobs[0]);
    state.jobs[0].file = "Sweep.java".into();
    inputs.jobs.get_mut("J1").unwrap().python = None;
    state.machines[0].core_limit = 10;
    state.machines[0].memory_limit = 20;
    state.jobs[2].priority = Priority::High;
    for job in &mut state.jobs[1..] {
        job.set.cores = Some(2);
        job.set.memory = Some(4);
    }
    let starts = plan_checked(&mut state, &inputs).starts;
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].id.as_str(), starts[0].cores, starts[0].memory), ("J3", 2, 4));
    assert_eq!(finish_times(&state, &inputs)["J2"], 130.);
    state.machines[0].memory_limit = 19;
    assert!(plan_checked(&mut state, &inputs).is_empty());
    assert!(state.jobs[2].why.contains("memory"));
    state.machines[0].memory_limit = 20;
    inputs.machines.entry("win".into()).or_default().commit_gb = Some(19.);
    assert_eq!(plan_checked(&mut state, &inputs).starts.len(), 1);
    inputs.jobs.get_mut("J3").unwrap().cpu.retry_commit_gb = 4.;
    assert!(!plan_checked(&mut state, &inputs).starts.iter().any(|s| s.id == "J3"));
    assert!(state.jobs[2].why.contains("Windows"));
}
