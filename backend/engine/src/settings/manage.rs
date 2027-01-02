//! Resolve on the database thread, check outside it, then commit only if the same computer is still there.

use super::{KIND, Record, apply_limits, paths, probe, refused, sentences};
use crate::shared::{Result, history, now};
use crate::{bridge, operations};
use comsolq_shared::work::{Action, Machine, Report, Request};
use rusqlite::{Connection, Transaction};
use serde_json::{Value, json};
use std::path::Path;

#[cfg(test)]
mod tests;

#[derive(PartialEq)]
pub struct Source {
    request: Request,
    id: String,
    previous: Option<Record>,
}

pub struct Prepared {
    source: Source,
    record: Option<Record>,
    pin: Option<bridge::Pin>,
}

fn check_name(name: &str) -> Result<String> {
    let id = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if id.is_empty()
        || name.trim() != name
        || name.chars().count() > 24
        || name.chars().any(char::is_control)
        || name.starts_with('-')
        || matches!(id.as_str(), "add" | "check" | "remove" | "auto")
    {
        return Err("Give the computer a distinct name of 1 to 24 characters.".into());
    }
    Ok(id)
}

fn unique(db: &Connection, id: &str, name: &str, address: Option<&str>) -> Result<()> {
    let mut query = db.prepare("SELECT id,name,address,removed_at IS NULL FROM machine WHERE id<>?")?;
    let mut rows = query.query([id])?;
    let name = name.to_lowercase();
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let label = row.get::<_, String>(1)?.to_lowercase();
        if key == name || label == name || label == id {
            return Err("Another computer already uses that name or ID.".into());
        }
        if row.get::<_, bool>(3)?
            && let Some(host) = address
            && row.get::<_, Option<String>>(2)?.is_some_and(|other| host.eq_ignore_ascii_case(&other))
        {
            return Err("Another computer already uses that SSH address.".into());
        }
    }
    Ok(())
}

fn unused(db: &Connection, id: &str) -> Result<()> {
    bridge::lifecycle::check_edit(db, id)?;
    let busy = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM attempt WHERE machine_id=?1 AND ended_at IS NULL)
             OR EXISTS(SELECT 1 FROM job WHERE asked_machine=?1 AND ended_at IS NULL)",
        [id],
        |row| row.get::<_, bool>(0),
    )?;
    if busy {
        return Err("Jobs are running on or fixed to this computer. Let them finish or change their machine.".into());
    }
    Ok(())
}

pub fn resolve(db: &Connection, request: &Request) -> Result<Source> {
    let Action::Machine(action) = &request.action else { return Err("Expected a computer command.".into()) };
    let id = match action {
        Machine::Add { name, .. } => check_name(name)?,
        Machine::Edit { machine, .. } | Machine::Remove { machine } | Machine::Check { machine } => {
            operations::resolve_machine(db, machine)?
        }
    };
    let previous = Record::get(db, &id)?;
    match action {
        Machine::Add { name, address, limits } => {
            if previous
                .as_ref()
                .is_some_and(|p| p.removed_at.is_none() || p.name != *name || p.address.as_ref() != Some(address))
            {
                return Err("This computer ID is already in use. Choose another name.".into());
            }
            probe::address(address)?;
            unique(db, &id, name, Some(address))?;
            super::validate_memory(Default::default(), limits)?;
            if limits.core_limit == Some(0) || limits.memory_limit == Some(0) {
                return Err("Cores and memory must be positive.".into());
            }
        }
        Machine::Edit { name, address, folder, comsol, limits, .. } => {
            let old = previous.as_ref().ok_or("Missing computer.")?;
            if old.address.is_some() && comsol.as_ref().is_some_and(|path| *path != old.info.comsol) {
                unused(db, &id)?;
            }
            if let Some(label) = name {
                check_name(label)?;
            }
            if let Some(host) = address {
                if old.address.is_none() {
                    return Err("This computer has no SSH address.".into());
                }
                probe::address(host)?;
                if Some(host) != old.address.as_ref() {
                    unused(db, &id)?;
                }
            }
            unique(db, &id, name.as_ref().unwrap_or(&old.name), address.as_deref().or(old.address.as_deref()))?;
            if name.is_none()
                && address.is_none()
                && folder.is_none()
                && comsol.is_none()
                && *limits == Default::default()
            {
                return Err("Name a setting to change.".into());
            }
        }
        Machine::Remove { .. } => {
            if previous.as_ref().is_none_or(|m| m.address.is_none()) {
                return Err("This computer holds the queue and cannot be removed.".into());
            }
            unused(db, &id)?;
        }
        Machine::Check { .. } => {
            if let Some(host) = previous.as_ref().and_then(|row| row.address.as_deref()) {
                probe::address(host)?;
            }
        }
    }
    Ok(Source { request: request.clone(), id, previous })
}

fn first_add(source: &Source, local_owner: bool) -> bool {
    local_owner
        && source.previous.is_none()
        && !source.request.context.dry_run
        && source.request.context.session.as_deref().is_none_or(|s| s.starts_with("wt:") || s.starts_with("terminal:"))
        && matches!(source.request.action, Action::Machine(Machine::Add { .. }))
}

pub fn prepare(source: Source, local_owner: bool) -> Result<Prepared> {
    let allow_install = first_add(&source, local_owner);
    let mut pin = None;
    let mut prepared = prepare_with(source, |host| {
        let helper = match bridge::inspect(host) {
            Ok(helper) => helper,
            Err(_) if allow_install && probe::provision::install(host)? => bridge::inspect(host).map_err(
                |_| "The Mac installed the helper but did not answer. Check its login service before adding it again.",
            )?,
            Err(error) => return Err(error),
        };
        pin = Some(helper.pin);
        Ok(helper.info)
    })?;
    prepared.pin = pin;
    Ok(prepared)
}

fn prepare_with(source: Source, inspect: impl FnOnce(&str) -> Result<probe::Description>) -> Result<Prepared> {
    let Action::Machine(action) = &source.request.action else { return Err("Expected a computer command.".into()) };
    let context = &source.request.context;
    if let Machine::Add { name, address, .. } = action {
        let record = if context.dry_run {
            None
        } else {
            Some(Record::new(source.id.clone(), name.clone(), Some(address.clone()), inspect(address)?))
        };
        return Ok(Prepared { source, record, pin: None });
    }
    let mut saved = source.previous.clone().ok_or("Missing computer.")?;
    match action {
        Machine::Check { .. } if context.dry_run => {}
        Machine::Check { .. } => {
            let info = match &saved.address {
                Some(host) => inspect(host)?,
                None => {
                    let mut info = probe::local()?;
                    if !saved.info.comsol.is_empty() {
                        info.comsol.clone_from(&saved.info.comsol);
                        info.version = paths::installation(Path::new(&info.comsol))?;
                    }
                    info
                }
            };
            saved.refresh(info, true);
        }
        Machine::Edit { name, address, folder, comsol, .. } => {
            if let Some(name) = name {
                saved.name.clone_from(name);
            }
            if let Some(host) = address
                && saved.address.as_ref() != Some(host)
            {
                if !context.dry_run {
                    saved.refresh(inspect(host)?, false);
                }
                saved.address = Some(host.clone());
            }
            if let Some(path) = folder {
                if saved.address.is_some() {
                    paths::remote(&saved.info.system, path)?;
                } else {
                    paths::jobs(Path::new(path), Path::new(&context.project))?;
                }
                saved.info.folder.clone_from(path);
            }
            if let Some(path) = comsol
                && (saved.address.is_none() || path != &saved.info.comsol)
            {
                saved.info.version = if saved.address.is_some() {
                    paths::remote(&saved.info.system, path)?;
                    String::new()
                } else {
                    paths::installation(Path::new(path))?
                };
                saved.info.comsol.clone_from(path);
            }
        }
        Machine::Remove { .. } => saved.removed_at = Some(now()),
        Machine::Add { .. } => unreachable!(),
    }
    Ok(Prepared { source, record: Some(saved), pin: None })
}

pub fn commit(db: &mut Connection, by: history::By, request: &Request, prepared: Prepared) -> Result<Report> {
    let tx = db.transaction()?;
    let Prepared { source, record, pin } = prepared;
    if source != resolve(&tx, request)? {
        return Err("The computer changed during the check. Try again.".into());
    }
    let Action::Machine(action) = &request.action else { return Err("Expected a computer command.".into()) };
    let Some(saved) = record else {
        let Machine::Add { name, address, limits } = action else { return Err("Missing computer.".into()) };
        return Ok(Report {
            message: format!(
                "Preview only. Check {address} over SSH. A first owner add can install a supplied Mac helper package. Add {name} if its resources allow these limits. No connection made."
            ),
            data: json!({"id":source.id, "name":name, "address":address, "limits":limits, "dryRun":true}),
            code: 0,
            undo: None,
        });
    };
    if request.context.dry_run && matches!(action, Machine::Check { .. }) {
        return Ok(Report {
            message: format!("Preview only. Check the hardware and COMSOL on {}. No connection made.", saved.name),
            data: json!({"id":saved.id, "dryRun":true}),
            code: 0,
            undo: None,
        });
    }
    if let Some(pin) = pin {
        bridge::register(&tx, &saved.id, &pin, matches!(action, Machine::Add { .. }))?;
    }
    if saved.address.is_some()
        && let Some(pin) = bridge::registered(&tx, &saved.id)?
        && saved.info.folder != pin.folder
    {
        return Err("The job folder must match the one approved on the helper.".into());
    }
    if matches!(action, Machine::Add { .. } | Machine::Remove { .. }) {
        bridge::lifecycle::reset(&tx, &saved.id)?;
    }
    saved.save(&tx)?;
    let name = &saved.name;
    let mut message = match action {
        Machine::Add { .. } => format!("Added {name}."),
        Machine::Edit { address, comsol, folder, .. } => {
            let mut text = format!("Changed {name}.");
            if let Some(host) = address {
                text.push_str(&format!(" SSH address is {host}."));
                if request.context.dry_run {
                    text.push_str(" No connection made. Limits are checked against the saved hardware.");
                }
            }
            if let Some(path) = comsol {
                text.push_str(&format!(" COMSOL folder is {path}."));
            }
            if let Some(path) = folder {
                text.push_str(&format!(" New jobs use {path}."));
            }
            text
        }
        Machine::Remove { .. } => format!("Removed {name}. Its past jobs stay in the history."),
        Machine::Check { .. } => {
            let info = &saved.info;
            let release = if info.comsol.is_empty() {
                "COMSOL was not found".into()
            } else if info.version.is_empty() {
                "The custom COMSOL folder is unverified".into()
            } else {
                format!("COMSOL {} in {}", info.version, info.comsol)
            };
            format!("{name} answered. {}, {} cores, {} MB. {release}.", info.system, info.cores, info.memory_mb)
        }
    };
    if let Machine::Add { limits, .. } | Machine::Edit { limits, .. } = action {
        if let Some(reason) = refused(&saved, limits) {
            return Err(reason.into());
        }
        apply_limits(&tx, by, &saved, limits)?;
        for line in sentences(&saved, limits) {
            message.push(' ');
            message.push_str(&line);
        }
    }
    if saved.address.is_some() && saved.removed_at.is_none() {
        if bridge::registered(&tx, &saved.id)?.is_none() {
            message.push_str(" Remove and add this computer to enable its helper.");
        } else if saved.info.version.is_empty() && !saved.info.comsol.is_empty() {
            message.push_str(" Use the installation approved on the helper to connect.");
        }
    }
    let machine = tx.query_row("SELECT * FROM machine WHERE id=?", [&saved.id], super::machine)?;
    let data = json!({"id":saved.id,"machine":machine,"dryRun":request.context.dry_run});
    let undo = if request.context.dry_run {
        message = format!("Preview only. {message}");
        tx.rollback()?;
        None
    } else {
        let event = if matches!(action, Machine::Check { .. }) {
            None
        } else {
            let after = Record::get(&tx, &saved.id)?;
            let before = json!({"previous":source.previous, "saved":after});
            Some(history::record(&tx, by, KIND, &message, Some(&before))?)
        };
        tx.commit()?;
        event
    };
    Ok(Report { message, data, code: 0, undo })
}

pub(super) fn undo(tx: &Transaction, before: &Value) -> Result<String> {
    let mut expected: Record = serde_json::from_value(before["saved"].clone())?;
    let current = Record::get(tx, &expected.id)?.ok_or("Missing computer.")?;
    expected.seen_at = current.seen_at;
    if current != expected {
        return Err("This computer has changed since then.".into());
    }
    let old: Option<Record> = serde_json::from_value(before["previous"].clone())?;
    let mut restored = old.unwrap_or_else(|| Record { removed_at: Some(now()), ..current.clone() });
    if restored.removed_at.is_some()
        || current.address != restored.address
        || current.address.is_some() && current.info.comsol != restored.info.comsol
    {
        unused(tx, &current.id)?;
    }
    if current.address == restored.address {
        restored.seen_at = current.seen_at;
    }
    if restored.removed_at.is_none() {
        unique(tx, &restored.id, &restored.name, restored.address.as_deref())?;
    }
    if restored.removed_at != current.removed_at {
        bridge::lifecycle::reset(tx, &restored.id)?;
    }
    restored.save(tx)?;
    Ok(format!("The settings of {} are as before.", restored.name))
}
