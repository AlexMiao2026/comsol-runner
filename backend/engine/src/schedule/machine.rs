use super::resources::Resources;
use super::{Choice, Demand, Inputs, Release, VictimRank};
use crate::memory::{Estimate, Pressure};
use crate::runs::worker::{Sample, size};
use comsolq_shared::python::PythonEnvironment;
use comsolq_shared::queue::{Gpu, Hold, HoldReason, Job, JobState, Priority};
use comsolq_shared::settings::Machine;
use std::collections::{HashMap, HashSet};

struct Candidate {
    id: String,
    rank: VictimRank,
    usage: Resources,
}

#[derive(Default)]
struct Stopping {
    ids: Vec<String>,
    usage: Resources,
}

pub(super) struct Computer<'a> {
    pub machine: &'a Machine,
    comsol: bool,
    python: Option<&'a [PythonEnvironment]>,
    candidates: Vec<Candidate>,
    stopping: HashMap<String, Stopping>,
    capacity: Resources,
    pub(super) active: Resources,
    measured_gb: f64,
    gpu_gb: f64,
    closed: Option<HoldReason>,
    gpu_job: Option<String>,
    pub(super) experiments: HashSet<String>,
    pub(super) pinned: HashSet<String>,
}

impl<'a> Computer<'a> {
    pub fn reserve_probes(&mut self, count: u32, sample: &Sample) {
        if self.machine.address.is_some() || count == 0 {
            return;
        }
        let memory = (count * (size::MEMORY_MB / 1024) as u32).max(sample.memory_mb.div_ceil(1024) as u32);
        self.active.add(Resources {
            cores: (count * size::CORES).max(sample.cores.ceil() as u32),
            memory,
            commit: f64::from(memory).max(sample.reserved_mb.unwrap_or(0) as f64 / 1024.),
            gpu: 0,
        });
    }

    pub fn probe_fits(&mut self) -> bool {
        self.count_live_use();
        let needed = Resources { gpu: 0, ..self.active };
        self.comsol
            && self.stopping.is_empty()
            && self.closed.is_none()
            && self.capacity.shortage(Resources::default(), needed).is_none()
    }

    /// Even the smallest job needs a core and a whole GB of memory.
    pub fn has_room(&self) -> bool {
        let minimum = Resources { cores: 1, memory: 1, commit: 1. / 1024., gpu: 0 };
        self.closed.is_none() && self.capacity.shortage(self.active, minimum).is_none()
    }

    pub fn new(machine: &'a Machine, inputs: &Inputs, python: Option<&'a [PythonEnvironment]>) -> Self {
        let limits = inputs.machines.get(&machine.id);
        let left = |total: u32, used: f64, limit: u32| limit.min((f64::from(total) - used.max(0.)).floor() as u32);
        let gpu = machine.gpu.as_ref().map_or(0., |card| f64::from(card.memory));
        let gpu_gb = limits.and_then(|l| l.gpu_gb).unwrap_or(gpu).min(gpu);
        let mut computer = Self {
            machine,
            candidates: Vec::new(),
            stopping: HashMap::new(),
            capacity: Resources {
                cores: left(machine.cores, machine.others.cores, machine.core_limit),
                memory: if machine.overbooking() {
                    machine.memory_limit
                } else {
                    left(machine.memory, machine.others.memory, machine.memory_limit)
                },
                commit: limits.and_then(|l| l.commit_gb).unwrap_or(f64::INFINITY),
                gpu: u32::from(machine.gpu_allowed && gpu_gb > 0.),
            },
            active: Resources::default(),
            measured_gb: 0.,
            gpu_gb,
            closed: machine.hold(),
            comsol: inputs.replay || !machine.comsol.is_empty(),
            python,
            gpu_job: None,
            experiments: HashSet::new(),
            pinned: HashSet::new(),
        };
        if computer.closed.is_none() {
            if let Some(c) = machine.commit {
                if c.pressure != Pressure::Normal {
                    computer.closed = Some(HoldReason::Commit {
                        required: c.limit_mb as f64 / 10240.,
                        available: c.free_mb as f64 / 1024.,
                    });
                }
            } else if limits.is_some_and(|l| l.commit_unavailable) {
                computer.closed = Some(HoldReason::CommitUnavailable);
            }
        }
        computer.check_pressure(0.);
        computer
    }

    pub fn reserve_active(&mut self, job: &Job, estimate: &Estimate) -> Resources {
        self.reserve_experiment(job);
        let used = job.in_use.as_ref();
        self.measured_gb += used.map_or(0., |u| u.memory.max(0.));
        let memory = job.memory.unwrap_or(self.machine.memory);
        let need = Resources {
            cores: job.cores.unwrap_or(self.machine.cores).max(used.map_or(0, |u| u.cores.ceil() as u32)),
            memory,
            commit: if self.machine.overbooking() {
                used.and_then(|u| u.commit).unwrap_or(0.)
            } else {
                estimate.commit_mb(memory, used.and_then(|u| u.commit).map(|gb| (gb * 1024.) as u64)) as f64 / 1024.
            },
            gpu: u32::from(job.gpu),
        };
        self.active.add(need);
        need
    }

    pub fn active(&mut self, job: &mut Job, now: f64, estimate: &Estimate, inputs: &Inputs) {
        let need = self.reserve_active(job, estimate);
        if job.gpu {
            self.gpu_job = (self.active.gpu == 1).then(|| job.id.clone());
        }
        let start = job.start.unwrap_or(now);
        let end = job
            .end
            .unwrap_or_else(|| {
                if (1..100).contains(&job.percent) && start < now {
                    start + (now - start) * 100. / f64::from(job.percent)
                } else {
                    start + estimate.seconds.unwrap_or(600.)
                }
            })
            .max(now + 1.);
        job.end = Some(end);
        if let Some(id) = inputs.cutoff_holds.get(&job.id) {
            let pending = self.stopping.entry(id.clone()).or_default();
            pending.ids.push(job.id.clone());
            pending.usage.add(need);
        } else if job.state == JobState::Running && job.priority != Priority::Cutoff && !job.paused {
            let demand = inputs.jobs.get(&job.id);
            if !demand.is_some_and(|d| d.collecting) {
                self.candidates.push(Candidate {
                    id: job.id.clone(),
                    rank: (job.priority, demand.map(|d| d.submitted).unwrap_or_default()),
                    usage: need,
                });
            }
        }
    }

    fn check_pressure(&mut self, managed: f64) {
        let total = if self.machine.memory_mb == 0 {
            f64::from(self.machine.memory)
        } else {
            f64::from(self.machine.memory_mb) / 1024.
        };
        let (used, total) = self.machine.ram.map_or((self.machine.others.memory + managed, total), |ram| {
            (f64::from(ram.used_mb) / 1024., f64::from(ram.total_mb) / 1024.)
        });
        let free = total - used;
        if matches!(self.closed, None | Some(HoldReason::Pressure { .. }))
            && self.machine.thresholds.pressure(used, total) != Pressure::Normal
        {
            self.closed = Some(HoldReason::Pressure {
                required: total * f64::from(100 - self.machine.thresholds.memory_hold_percent) / 100.,
                available: free.max(0.),
            });
        }
    }

    pub fn count_live_use(&mut self) {
        let m = self.machine;
        // A solver's first allocation can arrive between the slower machine samples.
        self.check_pressure(m.ours.memory.max(self.measured_gb));
        // Aggregate samples may include work which has no job in the queue. Count only the excess.
        let excess = |used: f64, active: u32| (used.ceil() as u32).saturating_sub(active);
        let memory = excess(m.ours.memory.max(self.measured_gb), self.active.memory);
        self.capacity.cores = self.capacity.cores.saturating_sub(excess(m.ours.cores, self.active.cores));
        // An overrun consumes physical headroom, never another booking's share of the budget.
        if !m.overbooking() {
            let physical = m.memory.saturating_sub(m.others.memory.ceil() as u32);
            self.capacity.memory = m.memory_limit.min(physical.saturating_sub(memory));
        }

        if m.gpu_in_use && self.active.gpu == 0 {
            self.capacity.gpu = 0;
        }
        self.candidates.sort_by_key(|c| std::cmp::Reverse(c.rank));
    }

    pub fn book_live(&mut self, job: &Job, choice: &Choice) {
        if choice.need.gpu > 0 && self.active.gpu == 0 {
            self.gpu_job = Some(job.id.clone());
        }
        self.book(job, choice);
    }

    fn reserve_experiment(&mut self, job: &Job) {
        if let Some(experiment) = &job.experiment {
            self.experiments.insert(experiment.id.clone());
        }
    }

    pub fn book(&mut self, job: &Job, choice: &Choice) {
        self.reserve_experiment(job);
        // A stopping run still occupies all of its resources until its worker confirms the end.
        self.active.add(choice.need.minus(choice.release.usage));
        if !choice.release.victims.is_empty() {
            self.candidates.retain(|c| !choice.release.victims.contains(&c.id));
        }
    }

    pub fn handover(&mut self, job: &mut Job, demand: &Demand) -> bool {
        let Some(pending) = self.stopping.get(&job.id) else { return false };
        job.why = format!("Waiting for {} to stop.", pending.ids.join(", "));
        if job.set.machine.as_ref().is_none_or(|id| *id == self.machine.id) {
            let occupied = self.active;
            self.active = occupied.minus(pending.usage);
            let choice = self.choose(0, job, demand, false);
            self.active = occupied;
            if let Ok(choice) = choice {
                self.active.add(choice.need.minus(pending.usage));
                self.reserve_experiment(job);
            }
        }
        true
    }

    pub fn choose(
        &self,
        index: usize,
        job: &Job,
        demand: &Demand,
        preempt: bool,
    ) -> Result<Choice, [Option<HoldReason>; 2]> {
        let booked = job.experiment.as_ref().is_some_and(|e| self.experiments.contains(&e.id));
        let runtime = || match &demand.python {
            Some(request) => match self.python {
                None => Some(HoldReason::Python { detail: "Waiting for the Python environment report.".into() }),
                Some(environments) => request.check_on(environments).err().map(|detail| HoldReason::Python { detail }),
            },
            None => (!self.comsol).then_some(HoldReason::NoComsol),
        };
        if let Some(reason) = self.closed.clone().or_else(runtime).or(booked.then_some(HoldReason::ExperimentBusy)) {
            let mut failures = [None, None];
            failures[usize::from(job.set.gpu == Some(Gpu::On))] = Some(reason);
            return Err(failures);
        }
        let mut best: Option<Choice> = None;
        let mut failures = [None, None];
        for gpu in [true, false] {
            if gpu && (job.set.gpu == Some(Gpu::Off) || (!job.can_use_gpu && job.set.gpu.is_none()))
                || !gpu && job.set.gpu == Some(Gpu::On)
            {
                continue;
            }
            match self.option(index, job, demand, gpu, preempt) {
                Ok(choice) if best.as_ref().is_none_or(|old| choice.better_than(old)) => best = Some(choice),
                Err(reason) => failures[usize::from(gpu)] = Some(reason),
                _ => {}
            }
        }
        best.ok_or(failures)
    }

    pub fn holds(&self, failures: [Option<HoldReason>; 2], holds: &mut Vec<Hold>) {
        for (gpu, reason) in [false, true].into_iter().zip(failures) {
            let Some(reason) = reason else { continue };
            let blocking_job = match reason {
                HoldReason::GpuBusy { .. } => self.gpu_job.clone(),
                _ => None,
            };
            holds.push(Hold { machine: self.machine.id.clone(), gpu, reason, blocking_job });
        }
    }

    fn option(&self, index: usize, job: &Job, demand: &Demand, gpu: bool, preempt: bool) -> Result<Choice, HoldReason> {
        if gpu {
            if demand.python.is_some() || !job.can_use_gpu || self.machine.gpu.is_none() {
                return Err(HoldReason::GpuUnavailable);
            }
            if !self.machine.gpu_allowed {
                return Err(HoldReason::GpuDisabled);
            }
            if demand.gpu_failed {
                return Err(HoldReason::GpuFailed);
            }
            if demand.estimate(&self.machine.id, true).gpu_gb > self.gpu_gb {
                return Err(HoldReason::GpuMemory {
                    required: demand.estimate(&self.machine.id, true).gpu_gb,
                    available: self.gpu_gb,
                });
            }
            if self.capacity.gpu == 0 {
                // A helper can report no free GPU memory without a known GPU user.
                return Err(if self.machine.gpu_in_use || self.active.gpu > 0 {
                    HoldReason::GpuBusy { required: 1, available: 0 }
                } else {
                    HoldReason::GpuUnavailable
                });
            }
        }
        let estimate = demand.estimate(&self.machine.id, gpu);
        let limit = self.machine.memory_limit;
        let (memory, source, limited) = booking(job, demand, estimate, limit);
        let (preferred, serial) = if demand.python.is_some() { (1, 1.) } else { cores(job, self.machine, gpu) };
        let most = job.set.cores.unwrap_or(preferred.min(self.capacity.cores));
        let least = job.set.cores.unwrap_or(1);
        let mut need = Resources {
            cores: least,
            memory,
            // An explicit overbooking budget allows staggered peaks. Actual Commit still gates admission.
            commit: if self.machine.overbooking() {
                estimate.commit_gb.max(1. / 1024.)
            } else {
                estimate.commit_mb(memory, None) as f64 / 1024.
            },
            gpu: u32::from(gpu),
        };
        // Other programs and active bookings can change. Only the configured or physical
        // limit tells us whether the request could ever fit on this computer as configured.
        let core_limit = self.machine.core_limit.min(self.machine.cores);
        if least > core_limit {
            return Err(HoldReason::CoreLimit {
                required: least,
                available: self.capacity.cores.saturating_sub(self.active.cores),
                limit: core_limit,
            });
        }
        if memory > limit {
            return Err(HoldReason::MemoryLimit {
                required: memory,
                available: self.capacity.memory.saturating_sub(self.active.memory),
                limit,
            });
        }
        // An impossible request must never trigger a stop. Report current free space even
        // when the total budget would also fall short.
        let release = if preempt && self.capacity.shortage(Resources::default(), need).is_none() {
            self.release_for(need)
        } else {
            Default::default()
        };
        let occupied = self.active.minus(release.usage);
        if let Some(reason) = self.capacity.shortage(occupied, need) {
            return Err(reason);
        }
        if memory == 0 || most == 0 {
            return Err(HoldReason::NoRoom);
        }
        need.cores = most.min(self.capacity.cores.saturating_sub(occupied.cores));
        let cost = |n: u32| serial + (1. - serial) / f64::from(n);
        let full = estimate.seconds.filter(|s| *s > 0. && s.is_finite()).unwrap_or(600.);
        let uses_pinned_host =
            job.set.machine.is_none() && job.experiment.as_ref().is_some_and(|e| self.pinned.contains(&e.id));
        // Each observed peak must fit on its own. Concurrent bookings can share the same headroom.
        if self.machine.overbooking() {
            need.commit = 0.;
        }
        // At equal predicted duration, spread Python jobs over the hosts with room for the most copies.
        let python_slots = if demand.python.is_some() {
            let free = self.capacity.minus(occupied);
            let slots = (free.cores / need.cores).min(free.memory / memory);
            if need.commit == 0. { slots } else { slots.min((free.commit / need.commit) as u32) }
        } else {
            0
        };
        Ok(Choice {
            python_slots,
            computer: index,
            seconds: full * (cost(need.cores) / cost(most)),
            need,
            source,
            limited,
            uses_pinned_host,
            repeats_failure: demand.last_failure.as_ref() == Some(&self.machine.id),
            release,
        })
    }

    fn release_for(&self, need: Resources) -> Release {
        let fits = |release| self.capacity.shortage(self.active.minus(release), need).is_none();
        let mut chosen = Vec::new();
        let mut release = Resources::default();
        for candidate in &self.candidates {
            chosen.push(candidate);
            release.add(candidate.usage);
            if !fits(release) {
                continue;
            }
            // A GPU or large memory booking can make an earlier CPU release unnecessary.
            for i in (0..chosen.len()).rev() {
                let less = release.minus(chosen[i].usage);
                if fits(less) {
                    release = less;
                    chosen.remove(i);
                }
            }
            return Release {
                victims: chosen.iter().map(|c| c.id.clone()).collect(),
                usage: release,
                most_protected: chosen.last().map(|c| c.rank),
            };
        }
        Default::default()
    }
}

pub(super) enum Booking {
    Fixed,
    Minimum,
    Limited,
    Estimate,
}

impl Booking {
    pub fn description(&self, estimate: &Estimate) -> String {
        match self {
            Self::Fixed => "as requested".into(),
            Self::Minimum => "as required by the script".into(),
            Self::Limited => format!("for a start on its own ({} GB {})", estimate.gb, estimate.source),
            Self::Estimate => estimate.source.clone(),
        }
    }
}

fn booking(job: &Job, demand: &Demand, estimate: &Estimate, limit: u32) -> (u32, Booking, bool) {
    let required = estimate.needed_gb.max(demand.minimum);
    if let Some(fixed) = job.set.memory
        && fixed >= required
    {
        return (fixed, Booking::Fixed, false);
    }
    if demand.minimum >= estimate.needed_gb && demand.minimum > job.set.memory.unwrap_or(estimate.gb) {
        return (demand.minimum, Booking::Minimum, false);
    }
    if estimate.gb > limit && required <= limit {
        return (limit, Booking::Limited, true);
    }
    (estimate.gb.max(required), Booking::Estimate, false)
}

fn cores(job: &Job, machine: &Machine, gpu: bool) -> (u32, f64) {
    match job.step.word.as_str() {
        "Frequency" if gpu => (16, 0.19),
        "Frequency" if machine.system.starts_with("macOS") => (12, 0.19),
        "Frequency" => (8, 0.19),
        "Eigenvalue" => (4, 0.45),
        "Image" => (2, 1.),
        _ => (8, 0.30),
    }
}
