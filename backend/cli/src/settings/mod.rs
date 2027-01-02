mod engine;
mod python;
mod recording;
pub use engine::engine;
pub(crate) use engine::wait_for_exit;
pub use python::python;
pub use recording::recording;

use crate::shared::{Args, Failure, Output, Runner, fields, table};
use comsolq_pages::settings::{Card, Memory};
use comsolq_shared::State;
use comsolq_shared::settings::{Change, HelperState, Machine, Request};
use comsolq_shared::work::{Action, Machine as Manage};

pub fn machine(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    if let Some(code) = args.value("--code")? {
        let name = args.word().ok_or_else(|| Failure::refused("Name the computer to change."))?;
        args.done()?;
        let id = named(&runner.state()?, &name)?.id.clone();
        return runner.work(Action::MachineCode { id, code });
    }
    let address = args.value("--ssh")?;
    let rename = args.value("--name")?;
    let comsol = args.value("--comsol")?;
    let folder = args.value("--folder")?;
    let cores = args.value("--cores")?;
    let memory = args.value("--memory")?;
    let memory_hold_percent = args.number("--memory-hold")?;
    let memory_freeze_percent = args.number("--memory-freeze")?;
    let memory_stop_percent = args.number("--memory-stop")?;
    let gpu = args.value("--gpu")?;
    let disk_keep = args.number("--keep-free")?;
    let (pause, resume) = (args.flag("--pause"), args.flag("--resume"));
    let (connect, stop) = (args.flag("--reconnect"), args.flag("--stop-helper"));
    if pause && resume {
        return Err(Failure::refused("Choose --pause or --resume."));
    }
    let metadata = address.is_some() || rename.is_some() || comsol.is_some() || folder.is_some();
    let changes = metadata
        || cores.is_some()
        || memory.is_some()
        || memory_hold_percent.is_some()
        || memory_freeze_percent.is_some()
        || memory_stop_percent.is_some()
        || gpu.is_some()
        || disk_keep.is_some()
        || pause
        || resume;
    let name = args.word();
    let target = if matches!(name.as_deref(), Some("add" | "check" | "remove")) {
        Some(args.word().filter(|s| !s.trim().is_empty()).ok_or_else(|| Failure::refused("Name a computer."))?)
    } else {
        None
    };
    args.done()?;
    if connect || stop {
        if connect == stop || changes || target.is_some() {
            return Err(Failure::refused("Use --reconnect or --stop-helper on its own with machine NAME."));
        }
        let name = name.filter(|s| !s.trim().is_empty()).ok_or_else(|| Failure::refused("Name a helper."))?;
        let denied = "Only the owner on the queue computer can control a helper.";
        if runner.context.session.as_deref().is_some_and(|s| !s.starts_with("wt:") && !s.starts_with("terminal:")) {
            return Err(Failure::refused(denied));
        }
        let state = runner.state()?;
        if state.via_helper {
            return Err(Failure::refused(denied));
        }
        let machine = named(&state, &name)?;
        if machine.address.is_none() {
            return Err(Failure::refused("This computer holds the queue."));
        }
        if runner.context.dry_run {
            let action = match (connect, machine.helper) {
                (true, Some(HelperState::Draining)) => "Cancel the pending stop",
                (true, _) => "Reconnect the registered helper",
                (false, _) => "Stop the helper after jobs and file transfers finish",
            };
            let message = format!("Preview only. {action} on {}.", machine.name);
            return Ok(Output::success(if runner.json {
                serde_json::json!({"message":message, "dryRun":true}).to_string()
            } else {
                message
            }));
        }
        return runner.change(Request::Helper { machine: machine.id.clone(), connect }).map(Output::success);
    }
    let limits = |machine: Option<&Machine>| -> Result<Change, Failure> {
        Ok(Change {
            core_limit: cores.as_deref().map(|n| most("--cores", n, machine.map(|m| m.cores))).transpose()?,
            memory_limit: memory.as_deref().map(|n| most("--memory", n, machine.map(|m| m.memory))).transpose()?,
            memory_hold_percent,
            memory_freeze_percent,
            memory_stop_percent,
            gpu_allowed: match gpu.as_deref() {
                None => None,
                Some("on") => Some(true),
                Some("off") => Some(false),
                Some(other) => return Err(Failure::refused(format!("--gpu is on or off, not \"{other}\"."))),
            },
            disk_keep,
            paused: (pause || resume).then_some(pause),
        })
    };
    if let Some(machine) = target {
        let action = match name.as_deref() {
            Some("add") if rename.is_none() && comsol.is_none() && folder.is_none() => Manage::Add {
                name: machine,
                address: address.ok_or_else(|| Failure::refused("Give the computer's address with --ssh."))?,
                limits: limits(None)?,
            },
            Some("check") if !changes => Manage::Check { machine },
            Some("remove") if !changes => Manage::Remove { machine },
            _ => return Err(Failure::refused("Change a computer with machine NAME and the new settings.")),
        };
        return runner.work(Action::Machine(action));
    }
    let state = runner.state()?;
    let Some(name) = name else {
        if changes {
            return Err(Failure::refused(format!("Name the computer to change: {}.", names(&state))));
        }
        if runner.json {
            let names: &[&str] = if state.machine_codes.is_empty() {
                &["now", "machines"]
            } else {
                &["now", "machines", "machineCodes"]
            };
            return Ok(Output::success(fields(&state, names)));
        }
        return Ok(Output::success(
            Memory::default().view(&state).cards.iter().map(text).collect::<Vec<_>>().join("\n\n"),
        ));
    };
    let machine = named(&state, &name)?;
    if !changes {
        let card = Memory::default().view(&state).cards.into_iter().find(|card| card.id == machine.id);
        return Ok(Output::success(if runner.json {
            let mut data = serde_json::json!(machine);
            if let Some(code) = state.machine_codes.get(&machine.id) {
                data["machineCode"] = code.clone().into();
            }
            data.to_string()
        } else {
            card.as_ref().map_or(String::new(), text)
        }));
    }
    let change = limits(Some(machine))?;
    if metadata || runner.context.dry_run {
        return runner.work(Action::Machine(Manage::Edit {
            machine: machine.id.clone(),
            name: rename,
            address,
            comsol,
            folder,
            limits: change,
        }));
    }
    runner.change(Request::Change { machine: machine.id.clone(), change }).map(Output::success)
}

/// By its name in the settings, or the beginning of it.
fn named<'a>(state: &'a State, name: &str) -> Result<&'a Machine, Failure> {
    let wanted = name.to_lowercase();
    let begins = |m: &&Machine| m.name.to_lowercase().starts_with(&wanted) || m.id == wanted;
    let found: Vec<&Machine> = state.machines.iter().filter(begins).collect();
    match found[..] {
        [one] => Ok(one),
        [] => Err(Failure::refused(format!("There is no computer \"{name}\", only {}.", names(state)))),
        _ => Err(Failure::refused(format!("\"{name}\" can mean several: {}.", names(state)))),
    }
}

fn names(state: &State) -> String {
    state.machines.iter().map(|m| &*m.name).collect::<Vec<_>>().join(", ")
}

/// A number, or `max` for all there is.
fn most(option: &str, text: &str, all: Option<u32>) -> Result<u32, Failure> {
    if text == "max" {
        all.ok_or_else(|| Failure::refused(format!("Use {option} max after the computer has been added.")))
    } else {
        text.parse().map_err(|_| Failure::refused(format!("{option} needs a whole number or max, not \"{text}\".")))
    }
}

fn text(card: &Card) -> String {
    let line = |name: &str, value: String| vec![String::new(), name.to_owned(), value];
    let mut rows: Vec<Vec<String>> = card.connection.iter().map(|fact| line(&fact.name, fact.value.clone())).collect();
    if let Some(code) = &card.code {
        rows.push(line("Code", code.clone()));
    }
    let cpu = &card.core_gauge;
    rows.push(line(&cpu.name, format!("{}, {}", cpu.text, cpu.usage)));
    rows.push(line("CPU layout", card.core_bands.iter().map(|g| g.label.as_str()).collect::<Vec<_>>().join(", ")));
    rows.push(line("Scheduling budget", format!("{}, {}", card.budget_summary, card.remaining)));
    let gpu = if card.gpu.usable && !card.gpu.allowed { ", COMSOL leaves it alone" } else { "" };
    rows.push(line("GPU", format!("{}{gpu}", card.gpu.text)));
    rows.push(line(
        "System RAM thresholds",
        card.bands.iter().map(|b| format!("{} > {}%", b.name, b.value)).collect::<Vec<_>>().join(", "),
    ));
    rows.push(line("RAM", card.ram.about.clone()));
    rows.push(line("Disk", format!("{}, {} GB stay free", card.disk.text, card.disk.keep)));
    format!("{}: {}\n{}\n{}", card.name, card.about, card.status.text, table(&rows, &[]))
}
