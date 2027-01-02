use super::*;
use comsolq_shared::queue::{Fixed, Gpu, InUse, JobState, Priority, RunCounts, Step};
use comsolq_shared::settings::{GpuCard, Machine, Usage};

fn machine(id: &str) -> Machine {
    Machine {
        id: id.into(),
        name: id.into(),
        address: None,
        system: "Windows".into(),
        core_groups: Vec::new(),
        chip: String::new(),
        cores: 24,
        core_limit: 20,
        memory: 64,
        memory_mb: 64 * 1024,
        ram: None,
        commit: None,
        cpu_load: None,
        gpu_load: None,
        probe_memory: None,
        memory_limit: 52,
        thresholds: Default::default(),
        recording: Default::default(),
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
        experiment: None,
        id: format!("J{n}"),
        batch: None,
        name: "Sweep".into(),
        project: "fan-noise".into(),
        agent: String::new(),
        file: "Sweep.java".into(),
        params: vec![],
        own: vec![],
        state: JobState::Waiting,
        attempts: 0,
        retries: 1,
        retries_used: 0,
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
        holds: vec![],
        error: String::new(),
        warning: String::new(),
        log_offsets: [0; 2],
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

// Keep the full Cargo test names stable for existing exact filters.
include!("tests/dispatch.rs");
include!("tests/capacity.rs");
include!("tests/python.rs");
include!("tests/cutoff.rs");
include!("tests/seeded_queues.rs");
