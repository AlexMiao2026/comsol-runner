mod delivery;
mod edit;
mod mail;
mod memory_error;
mod messages;
mod reports;
mod selection;
#[cfg(test)]
mod tests;

pub use delivery::{Delivery, Wake};
pub use edit::undo;
pub use mail::alerts;
pub(crate) use memory_error::{MemoryError, stage as error_stage};
pub use messages::ended;
pub use selection::{
    Selection, choices, resolve as resolve_machine, select, select_current, select_folders, select_named,
};
pub(crate) use selection::{members, python_target};

use crate::shared::{Result, history};
use comsolq_shared::{
    State,
    work::{Action, Report, Request},
};
use rusqlite::{Connection, OptionalExtension};

pub const KIND: &str = "changed";
const TEXT_LIMIT: usize = 9850;

pub fn act(
    db: &mut Connection,
    by: history::By,
    request: &Request,
    state: &State,
    inputs: &comsolq_engine::schedule::Inputs,
    delivery: &mut Delivery,
    readings: &crate::execution::live::Readings,
) -> Result<Report> {
    let ctx = &request.context;
    delivery.visit(ctx);
    let mut report = match &request.action {
        Action::RegisterProject { .. } | Action::MachineCode { .. } => register(db, by, request),
        Action::LinkExperiment { job, experiment } => crate::experiments::link::link(db, by, job, experiment, ctx),
        Action::Show { jobs, lines, follow } => reports::show(db, jobs, *lines, *follow, state, readings),
        Action::Wait { jobs, wake } => mail::wait(db, ctx, jobs, *wake, state, delivery),
        Action::Inbox { all } => mail::inbox(db, ctx, *all, delivery),
        Action::Prefix => mail::inbox(db, ctx, false, delivery),
        Action::Receipt { token, json } => delivery.receipt(db, ctx, *token, *json),
        Action::Retries { default } => retry_default(db, by, ctx.dry_run, *default),
        Action::Mine => reports::mine(db, ctx),
        Action::History { last_seconds, project, state, search, before } => {
            reports::history(db, ctx, *last_seconds, project.as_deref(), state.as_deref(), search.as_deref(), *before)
        }
        _ => edit::change(db, by, request, state, inputs),
    }?;
    if let Some((end, _)) = report.message.char_indices().nth(TEXT_LIMIT) {
        report.message.truncate(end);
        report.message.push_str(if report.data["messages"].is_array() {
            "\nFor all messages use comsolq inbox --all --json."
        } else {
            "\nFor the full answer repeat the command with --json."
        });
    }
    Ok(report)
}

pub(crate) fn default_retries(db: &Connection) -> Result<u32> {
    let value = db
        .query_row("SELECT value FROM setting WHERE name='default_retries'", [], |r| r.get::<_, String>(0))
        .optional()?;
    Ok(value.map(|s| s.parse()).transpose()?.unwrap_or_else(comsolq_shared::queue::default_retries))
}

fn retry_default(db: &mut Connection, by: history::By, dry: bool, requested: Option<u32>) -> Result<Report> {
    let previous = default_retries(db)?;
    let limit = requested.unwrap_or(previous);
    let mut message = format!("Default retries for new jobs: {limit}.");
    if dry && requested.is_some() {
        message = format!("Preview. {message} Nothing has changed.");
    } else if limit != previous {
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO setting VALUES('default_retries',?) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            [limit.to_string()],
        )?;
        history::record(&tx, by, "registered", &message, None)?;
        tx.commit()?;
    }
    Ok(Report { message, data: serde_json::json!({"retries":limit,"previous":previous}), code: 0, undo: None })
}

fn register(db: &mut Connection, by: history::By, request: &Request) -> Result<Report> {
    let tx = db.transaction()?;
    let (mut message, data) = match &request.action {
        Action::RegisterProject { code, name } => {
            let code = comsolq_shared::experiment::code(code)?;
            crate::experiments::register(&tx, &code, name)?;
            (format!("Registered {name} as {code}."), serde_json::json!({"name":name,"code":code}))
        }
        Action::MachineCode { id, code } => {
            let id = resolve_machine(&tx, id)?;
            let code = code.to_ascii_uppercase();
            crate::experiments::set_machine(&tx, &id, &code)?;
            (format!("Set the code for {id} to {code}."), serde_json::json!({"id":id,"code":code}))
        }
        _ => unreachable!(),
    };
    if request.context.dry_run {
        message = format!("Preview. {message} Nothing has changed.");
        tx.rollback()?;
    } else {
        history::record(&tx, by, "registered", &message, None)?;
        tx.commit()?;
    }
    Ok(Report { message, data, code: 0, undo: None })
}
