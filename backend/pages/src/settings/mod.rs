#[cfg(test)]
mod tests;

use crate::shared::{
    HelperControl, Next, RamReading, Remark, ResourceUsage, System, Tone, closed_tone, owner_work, ram, resources,
};
use comsolq_shared::settings::{self, Change, Machine, Recording};
use comsolq_shared::work::{Action, Machine as Command};
use comsolq_shared::{Answer, Request, State, words};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default)]
pub struct Memory {
    pub(crate) focus: Option<String>,
    pub(crate) visit: u32,
    /// The limit under the mouse. It counts when the mouse lets go.
    dragged: Option<Dragged>,
    adding: bool,
    pending: Vec<Command>,
}

#[derive(Debug, PartialEq)]
struct Dragged {
    machine: String,
    limit: Limit,
    value: u32,
}

/// What the owner does on this page.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum SettingsIntent {
    RegisterProject {
        name: String,
        code: String,
    },
    MachineCode {
        machine: String,
        code: String,
    },
    Record {
        machine: String,
        enabled: bool,
        interval: u8,
    },
    /// The mouse holds the limit here.
    Drag {
        machine: String,
        limit: Limit,
        value: u32,
    },
    /// It let go.
    Limit {
        machine: String,
        limit: Limit,
        value: u32,
    },
    Gpu {
        machine: String,
        allowed: bool,
    },
    /// GB of disk that stay free.
    Keep {
        machine: String,
        gb: u32,
    },
    /// Whether it gets new jobs.
    Takes {
        machine: String,
        jobs: bool,
    },
    Helper {
        machine: String,
        connect: bool,
    },
    Edit {
        machine: String,
        field: MachineField,
        value: String,
    },
    Check {
        machine: String,
    },
    Remove {
        machine: String,
    },
    Adding {
        open: bool,
    },
    Add {
        name: String,
        address: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum MachineField {
    Name,
    Address,
    Comsol,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct MachineSetting {
    pub name: String,
    pub value: String,
    /// Absent for the description of the computer that holds the queue.
    pub field: Option<MachineField>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Enum))]
pub enum Limit {
    Cores,
    Memory,
    MemoryHold,
    MemoryFreeze,
    MemoryStop,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SettingsView {
    pub cards: Vec<Card>,
    /// An older queue does not accept code settings.
    pub codes: Option<CodeSettings>,
    /// The card requested from Queen. A normal visit opens the full list at the top.
    pub focus: Option<String>,
    pub visit: u32,
    pub add: Option<NewComputer>,
    pub intervals: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct CodeSettings {
    pub projects: Vec<ProjectCode>,
    pub project_help: String,
    pub machine_help: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ProjectCode {
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct NewComputer {
    pub connecting: bool,
    pub help: String,
}

/// One computer.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Card {
    pub id: String,
    pub code: Option<String>,
    pub name: String,
    pub system: System,
    /// What it has, in one line.
    pub about: String,
    pub status: Remark,
    pub helper: Option<HelperControl>,
    /// How it is reached, and its folders.
    pub connection: Vec<MachineSetting>,
    pub can_remove: bool,
    pub busy: String,
    pub core_bands: Vec<CoreBand>,
    pub physical_fraction: f64,
    pub physical_label: String,
    pub virtual_label: String,
    pub booked_fraction: f64,
    pub normal: String,
    pub bands: Vec<ThresholdField>,
    pub core_gauge: Gauge,
    pub budget_gauge: Gauge,
    pub budget_summary: String,
    pub booked: String,
    pub remaining: String,
    pub resources: ResourceUsage,
    pub ram: RamReading,
    pub recording: bool,
    pub interval: u8,
    pub recording_hint: String,
    pub pressure_help: String,
    pub gpu: Gpu,
    pub disk: Disk,
    pub takes_jobs: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct CoreBand {
    pub label: String,
    pub cores: u32,
    /// Number of visible thread cells per core. Missing topology gets one neutral cell.
    pub rows: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct ThresholdField {
    pub limit: Limit,
    pub name: String,
    pub value: u32,
}

/// A bar for what a computer has, with the limit for jobs and what is in use now.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Gauge {
    pub limit: Limit,
    pub name: String,
    /// `20 of 24`
    pub text: String,
    pub value: u32,
    pub most: u32,
    pub entry_suffix: String,
    pub usage: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Gpu {
    pub text: String,
    /// COMSOL can use it.
    pub usable: bool,
    /// COMSOL may use it.
    pub allowed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Disk {
    pub text: String,
    /// The part of it that is in use, from 0 to 1.
    pub used: f64,
    /// GB that stay free.
    pub keep: u32,
}

impl Memory {
    pub fn act(&mut self, intent: SettingsIntent) -> Next {
        let (machine, change) = match intent {
            SettingsIntent::RegisterProject { name, code } => {
                let action = Action::RegisterProject { name: name.trim().into(), code: code.trim().into() };
                return Next::Ask(owner_work(action, false));
            }
            SettingsIntent::MachineCode { machine, code } => {
                return Next::Ask(owner_work(Action::MachineCode { id: machine, code: code.trim().into() }, false));
            }
            SettingsIntent::Record { machine, enabled, interval } => {
                return Next::Ask(
                    settings::Request::Record { machine, recording: Recording { enabled, interval } }.into(),
                );
            }
            SettingsIntent::Drag { machine, limit, value } => {
                self.dragged = Some(Dragged { machine, limit, value });
                return Next::Draw;
            }
            SettingsIntent::Limit { machine, limit, value } => {
                let change = match limit {
                    Limit::Cores => Change { core_limit: Some(value), ..Change::default() },
                    Limit::Memory => Change { memory_limit: Some(value), ..Change::default() },
                    Limit::MemoryHold => Change { memory_hold_percent: Some(value), ..Change::default() },
                    Limit::MemoryFreeze => Change { memory_freeze_percent: Some(value), ..Change::default() },
                    Limit::MemoryStop => Change { memory_stop_percent: Some(value), ..Change::default() },
                };
                self.dragged = Some(Dragged { machine: machine.clone(), limit, value });
                (machine, change)
            }
            SettingsIntent::Gpu { machine, allowed } => {
                (machine, Change { gpu_allowed: Some(allowed), ..Change::default() })
            }
            SettingsIntent::Keep { machine, gb } => (machine, Change { disk_keep: Some(gb), ..Change::default() }),
            SettingsIntent::Takes { machine, jobs } => (machine, Change { paused: Some(!jobs), ..Change::default() }),
            SettingsIntent::Helper { machine, connect } => return HelperControl::request(machine, connect),
            SettingsIntent::Adding { open } => {
                if self.pending_for(None).is_none() {
                    self.adding = open;
                }
                return Next::Draw;
            }
            SettingsIntent::Add { name, address } => {
                self.adding = true;
                return self.send(Command::Add {
                    name: name.trim().into(),
                    address: address.trim().into(),
                    limits: Change::default(),
                });
            }
            SettingsIntent::Check { machine } => return self.send(Command::Check { machine }),
            SettingsIntent::Remove { machine } => return self.send(Command::Remove { machine }),
            SettingsIntent::Edit { machine, field, value } => {
                let edit = |which| (field == which).then(|| value.trim().to_owned());
                return self.send(Command::Edit {
                    machine,
                    name: edit(MachineField::Name),
                    address: edit(MachineField::Address),
                    comsol: edit(MachineField::Comsol),
                    folder: edit(MachineField::Folder),
                    limits: Change::default(),
                });
            }
        };
        Next::Ask(settings::Request::Change { machine, change }.into())
    }

    fn pending_for(&self, id: Option<&str>) -> Option<&Command> {
        self.pending.iter().find(|command| target(command) == id)
    }

    fn send(&mut self, command: Command) -> Next {
        if self.pending_for(target(&command)).is_some() {
            return Next::Draw;
        }
        self.pending.push(command.clone());
        Next::Ask(owner_work(Action::Machine(command), false))
    }

    /// A different card may still be connecting or have a limit under the mouse.
    pub(crate) fn answered(&mut self, request: &Request, answer: &Answer) -> bool {
        if let Request::Work(work) = request
            && let Action::Machine(command) = &work.action
            && let Some(index) = self.pending.iter().position(|pending| pending == command)
        {
            self.pending.swap_remove(index);
            if matches!(command, Command::Add { .. }) && matches!(answer, Answer::Report(report) if report.code == 0) {
                self.adding = false;
            }
        }
        if let Request::Settings(settings::Request::Change { machine, change }) = request
            && let Some(dragged) = &self.dragged
            && dragged.machine == *machine
            && match dragged.limit {
                Limit::Cores => change.core_limit,
                Limit::Memory => change.memory_limit,
                Limit::MemoryHold => change.memory_hold_percent,
                Limit::MemoryFreeze => change.memory_freeze_percent,
                Limit::MemoryStop => change.memory_stop_percent,
            } == Some(dragged.value)
        {
            self.dragged = None;
        }
        false
    }

    pub fn view(&self, state: &State) -> SettingsView {
        SettingsView {
            codes: (state.experiment_version > 0).then(|| CodeSettings {
                project_help: "Each project has a unique code using letters A to Z.".into(),
                machine_help: "The suffix records the computer that ran the job. Changes apply to new runs.".into(),
                projects: state
                    .project_codes
                    .iter()
                    .map(|(code, name)| ProjectCode { name: name.clone(), code: code.clone() })
                    .collect(),
            }),
            visit: self.visit,
            focus: self.focus.as_ref().filter(|id| state.machine(id).is_some()).cloned(),
            intervals: Recording::INTERVALS.to_vec(),
            cards: state.machines.iter().map(|m| self.card(state, m)).collect(),
            add: self.adding.then(|| NewComputer {
                connecting: self.pending_for(None).is_some(),
                help: "Use the address you use with SSH. The runner checks the computer and looks for COMSOL.".into(),
            }),
        }
    }

    fn card(&self, state: &State, machine: &Machine) -> Card {
        let gpu = machine.gpu.as_ref();
        let levels = machine.thresholds;
        let booked = machine.booked_memory(&state.jobs);
        let budget = self.value(machine, Limit::Memory, machine.memory_limit);
        let most = settings::budget_ceiling(machine.memory);
        let fraction = |gb: u32| (f64::from(gb) / f64::from(most)).min(1.);
        let core_limit = self.value(machine, Limit::Cores, machine.core_limit);
        let threads = machine.core_groups.iter().map(|group| i64::from(group.threads)).sum::<i64>();
        let bands: Vec<_> = [
            (Limit::MemoryHold, "Hold", levels.memory_hold_percent),
            (Limit::MemoryFreeze, "Freeze", levels.memory_freeze_percent),
            (Limit::MemoryStop, "Stop", levels.memory_stop_percent),
        ]
        .into_iter()
        .map(|(limit, name, value)| ThresholdField {
            limit,
            name: name.into(),
            value: self.value(machine, limit, value),
        })
        .collect();
        Card {
            normal: format!("Normal ≤ {}%", bands[0].value),
            bands,
            id: machine.id.clone(),
            code: state.machine_codes.get(&machine.id).cloned(),
            name: machine.name.clone(),
            system: System::of(&machine.system),
            about: words::listed([
                &*machine.chip,
                &words::plural(machine.cores, "core"),
                &if threads > 0 { words::plural(threads, "thread") } else { String::new() },
                &words::gb(machine.memory.into()),
                gpu.map_or("", |gpu| &gpu.name),
                &machine.system,
            ]),
            status: status(machine, state.now),
            ram: ram(state, &machine.id),
            recording: machine.recording.enabled,
            interval: machine.recording.interval,
            recording_hint: if machine.recording.enabled {
                format!("Save history for {} only.", machine.name)
            } else {
                "History paused. Live readings and protection stay on.".into()
            },
            core_bands: core_bands(machine),
            physical_fraction: fraction(machine.memory),
            physical_label: format!("{} GB physical", machine.memory),
            virtual_label: format!("+{} GB virtual", most.saturating_sub(machine.memory)),
            booked_fraction: fraction(booked),
            pressure_help: "Hold delays new starts. A job over its own booking gets a warning. Only those jobs can be frozen or stopped."
                .into(),
            resources: resources(state, machine),
            helper: HelperControl::of(state, machine),
            connection: connection(machine),
            can_remove: machine.address.is_some(),
            busy: match self.pending_for(Some(&machine.id)) {
                Some(Command::Check { .. }) => "Checking…",
                Some(Command::Edit { .. }) => "Saving…",
                Some(Command::Remove { .. }) => "Removing…",
                _ => "",
            }
            .into(),
            budget_summary: format!("{booked} of {budget} GB booked"),
            booked: format!("{booked} GB booked"),
            remaining: format!("{} GB left", budget.saturating_sub(booked)),
            core_gauge: Gauge {
                limit: Limit::Cores, name: "CPU cores".into(), value: core_limit, most: machine.cores,
                text: format!("{core_limit} of {}", machine.cores),
                entry_suffix: format!("of {} cores", machine.cores),
                usage: if machine.live_percent(state.now, machine.cpu_load).is_some() {
                    format!("In use · Jobs {} · Others {}", machine.ours.cores.round(), machine.others.cores.round())
                } else {
                    "In use · Jobs — · Others —".into()
                },
            },
            budget_gauge: Gauge {
                limit: Limit::Memory, name: "Memory budget".into(), value: budget, most,
                text: format!("{budget} GB of {most} GB"),
                entry_suffix: format!("GB of {most} GB"),
                usage: String::new(),
            },
            gpu: Gpu {
                text: gpu.map_or("None that COMSOL can use".into(), |gpu| {
                    words::listed([
                        &*gpu.name,
                        &format!("{} GB", gpu.memory),
                        "one job at a time",
                        if machine.gpu_in_use { "in use" } else { "" },
                    ])
                }),
                usable: gpu.is_some(),
                allowed: machine.gpu_allowed,
            },
            disk: Disk {
                text: format!("{} of {} free", words::gb(machine.disk), words::gb(machine.disk_total)),
                used: if machine.disk_total > 0.0 { 1.0 - machine.disk / machine.disk_total } else { 0.0 },
                keep: machine.disk_keep,
            },
            takes_jobs: !machine.paused,
        }
    }

    fn value(&self, machine: &Machine, limit: Limit, value: u32) -> u32 {
        self.dragged.as_ref().filter(|d| d.machine == machine.id && d.limit == limit).map_or(value, |d| d.value)
    }
}

fn core_bands(machine: &Machine) -> Vec<CoreBand> {
    if machine.core_groups.is_empty() {
        return vec![CoreBand { label: words::plural(machine.cores, "core"), cores: machine.cores, rows: 1 }];
    }
    machine
        .core_groups
        .iter()
        .map(|group| CoreBand {
            label: format!("{} {} · {}", group.cores, group.name, words::plural(group.threads, "thread")),
            cores: group.cores,
            rows: if group.threads == group.cores.saturating_mul(2) { 2 } else { 1 },
        })
        .collect()
}

fn status(machine: &Machine, now: f64) -> Remark {
    let closed = machine.closed(now);
    let comsol =
        if machine.version.is_empty() { "COMSOL was not found".into() } else { format!("COMSOL {}", machine.version) };
    let state = match () {
        () if !closed.is_empty() => &*closed,
        () if machine.address.is_some() => "Connected",
        () => "Ready",
    };
    Remark {
        text: if machine.online { format!("{state}, {comsol}") } else { state.into() },
        tone: match () {
            () if machine.helper.is_some() => closed_tone(machine),
            () if !machine.online || machine.version.is_empty() => Tone::Bad,
            () if !closed.is_empty() => Tone::Warn,
            () => Tone::Good,
        },
    }
}

fn target(command: &Command) -> Option<&str> {
    match command {
        Command::Check { machine } | Command::Edit { machine, .. } | Command::Remove { machine } => Some(machine),
        Command::Add { .. } => None,
    }
}

fn connection(machine: &Machine) -> Vec<MachineSetting> {
    let setting = |name: &str, value: &str, field| MachineSetting { name: name.into(), value: value.into(), field };
    vec![
        setting("Name", &machine.name, Some(MachineField::Name)),
        match &machine.address {
            Some(address) => setting("SSH address", address, Some(MachineField::Address)),
            None => setting("This computer", "The runner works here and keeps the files of all jobs here.", None),
        },
        setting("COMSOL folder", &machine.comsol, Some(MachineField::Comsol)),
        setting("Job folder", &machine.folder, Some(MachineField::Folder)),
    ]
}
