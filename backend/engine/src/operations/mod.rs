//! Changes to individual jobs, reports, and messages for the agent that submitted them.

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
pub(crate) use selection::members;
pub use selection::{
    Selection, choices, resolve as resolve_machine, select, select_current, select_folders, select_named,
};

use crate::shared::{Result, history};
use comsolq_shared::{
    State,
    work::{Action, Report, Request},
};
use rusqlite::Connection;

pub const KIND: &str = "changed";
const TEXT_LIMIT: usize = 9850;

pub fn act(
    db: &mut Connection,
    by: history::By,
    request: &Request,
    state: &State,
    inputs: &comsolq_engine::schedule::Inputs,
    delivery: &mut Delivery,
) -> Result<Report> {
    let ctx = &request.context;
    delivery.visit(ctx);
    let mut report = match &request.action {
        Action::Show { jobs, lines, follow } => reports::show(db, ctx, jobs, *lines, *follow, state),
        Action::Wait { jobs, wake } => mail::wait(db, ctx, jobs, *wake, state, delivery),
        Action::Inbox { all } => mail::inbox(db, ctx, *all, delivery),
        Action::Prefix => mail::inbox(db, ctx, false, delivery),
        Action::Receipt { token, json } => delivery.receipt(db, ctx, *token, *json),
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
