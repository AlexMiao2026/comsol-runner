//! The first message is a snapshot. A slow reader restarts with another snapshot.
use crate::{
    State,
    queue::{Candidate, Job},
    settings::{Machine, Sample},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pulse {
    pub now: f64,
    pub machines: Vec<Machine>,
    pub jobs: Vec<(usize, Job)>,
    pub next: Option<Vec<Candidate>>,
    // Keep the common prefix, including when the recorder compacts old buckets.
    history: BTreeMap<String, (usize, Vec<Sample>)>,
}

impl Pulse {
    /// A worker reading changes job rows without changing queue history or bookings.
    pub fn readings(now: f64, machines: Vec<Machine>, jobs: Vec<(usize, Job)>) -> Self {
        Self { now, machines, jobs, next: None, history: BTreeMap::new() }
    }

    pub fn between(old: &State, new: &State) -> Option<Self> {
        if old.paused != new.paused
            || old.experiment_version != new.experiment_version
            || old.python_version != new.python_version
            || old.retry_version != new.retry_version
            || old.python_environments != new.python_environments
            || old.project_codes != new.project_codes
            || old.machine_codes != new.machine_codes
            || old.projects != new.projects
            || old.batches != new.batches
            || old.via_helper != new.via_helper
            || old.run_counts != new.run_counts
            || old.project_counts != new.project_counts
            || old.timeline != new.timeline
            || old.folders != new.folders
            || old.jobs.len() != new.jobs.len()
            || old.memory_history.keys().any(|id| !new.memory_history.contains_key(id))
        {
            return None;
        }
        let jobs = new
            .jobs
            .iter()
            .zip(&old.jobs)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, (job, _))| (i, job.clone()))
            .collect();
        let mut history = BTreeMap::new();
        for (id, series) in &new.memory_history {
            let before = old.memory_history.get(id);
            if before == Some(series) {
                continue;
            }
            let keep = before.map_or(0, |samples| samples.iter().zip(series).take_while(|(a, b)| a == b).count());
            history.insert(id.clone(), (keep, series[keep..].to_vec()));
        }
        Some(Self {
            now: new.now,
            machines: new.machines.clone(),
            jobs,
            next: (old.next_up != new.next_up).then(|| new.next_up.clone()),
            history,
        })
    }

    pub fn apply(self, state: &mut State) {
        state.now = self.now;
        state.machines = self.machines;
        for (index, job) in self.jobs {
            state.jobs[index] = job;
        }
        if let Some(next) = self.next {
            state.next_up = next;
        }
        for (id, (keep, tail)) in self.history {
            let samples = state.memory_history.entry(id).or_default();
            samples.truncate(keep);
            samples.extend(tail);
        }
    }
}

#[test]
fn a_registration_or_protocol_upgrade_restarts_the_snapshot() {
    let old = State::default();
    let legacy = serde_json::to_value(&old).unwrap();
    for key in ["experimentVersion", "pythonVersion", "pythonEnvironments", "projectCodes", "machineCodes"] {
        assert!(legacy.get(key).is_none());
    }
    let mut new: State = serde_json::from_value(legacy).unwrap();
    new.machine_codes.insert("win".into(), "W".into());
    assert!(Pulse::between(&old, &new).is_none());
    new.machine_codes.clear();
    new.project_codes.insert("FN".into(), "fan-noise".into());
    assert!(Pulse::between(&old, &new).is_none());
    new.project_codes.clear();
    new.python_version = 1;
    assert!(Pulse::between(&old, &new).is_none());
    new.python_version = 0;
    new.python_environments.insert(
        "win".into(),
        vec![crate::python::PythonEnvironment {
            name: "default".into(),
            version: "3.13".into(),
            platform: "win32".into(),
            ..Default::default()
        }],
    );
    assert!(Pulse::between(&old, &new).is_none());
    let wire = serde_json::to_value(&new).unwrap();
    assert_eq!(wire["pythonEnvironments"]["win"][0]["version"], "3.13");
    assert_eq!(serde_json::from_value::<State>(wire).unwrap(), new);
    new.python_environments.clear();
    new.experiment_version = 1;
    assert!(Pulse::between(&old, &new).is_none());
}

#[test]
fn a_pulse_preserves_peaks_across_appends_compaction_and_removal() {
    use crate::settings::Pressure;
    let low = (1, 10, 80, Pressure::Normal);
    let high = (2, 79, 80, Pressure::Freeze);
    let mut before = State::default();
    for samples in [vec![low], vec![low, high], vec![high]] {
        let mut new = before.clone();
        new.memory_history.insert("local".into(), samples);
        let pulse = Pulse::between(&before, &new).unwrap();
        pulse.apply(&mut before);
        assert_eq!(before, new);
    }
    assert!(Pulse::between(&before, &State::default()).is_none());
}
