//! A worker prepares the captured inputs. Only the engine can publish the result.

mod batch;
mod check;
pub mod measure;
mod publish;
mod stage;
#[cfg(test)]
pub(crate) mod tests;

use crate::gateway::Intake;
use crate::shared::{Result, history};
pub(crate) use check::{file_name as input_name, script as inspect_script};
use comsolq_shared::{
    State,
    settings::Machine,
    work::{self, Action, Measure},
};
use rusqlite::Connection;
pub(crate) use stage::{leaf, path_relative_to};

pub struct Source {
    action: Action,
    project: batch::Project,
    previous: Vec<batch::Item>,
    intake: Intake,
}

pub enum Prepared {
    Number,
    Submit(stage::Batch),
}

#[cfg(test)]
pub fn resolve(db: &Connection, request: &work::Request) -> Result<Source> {
    let mut request = request.clone();
    let intake = if matches!(request.action, Action::Submit(_)) {
        crate::gateway::capture_work(&mut request)?
    } else {
        Intake::default()
    };
    resolve_from(db, &request, intake)
}

pub fn resolve_from(db: &Connection, request: &work::Request, intake: Intake) -> Result<Source> {
    let (project, previous) = match &request.action {
        Action::Again { jobs, .. } => batch::previous(db, jobs, &request.context)?,
        Action::Submit(submit) => (batch::Project::new(&request.context, submit.project.as_deref())?, Vec::new()),
        Action::Measure(_) => (batch::Project::new(&request.context, None)?, Vec::new()),
        _ => return Err("Expected submit, again or measure.".into()),
    };
    Ok(Source { action: request.action.clone(), project, previous, intake })
}

pub fn prepare(source: Source, machine: &Machine) -> Result<Prepared> {
    let mut items = match &source.action {
        Action::Measure(Measure::Unknowns { .. }) => return Ok(Prepared::Number),
        Action::Submit(submit) => batch::expand(submit)?,
        Action::Again { .. } => source.previous,
        _ => return Err("Expected submit, again or measure.".into()),
    };
    if let Action::Again { change, .. } = &source.action
        && let Some(keep) = change.keep_model
    {
        for item in &mut items {
            item.keep = keep;
        }
    }
    Ok(Prepared::Submit(stage::prepare(source.project, machine, items, &source.intake)?))
}

pub fn commit(
    db: &mut Connection,
    by: history::By<'_>,
    request: &work::Request,
    prepared: Prepared,
    state: &State,
    inputs: &comsolq_engine::schedule::Inputs,
) -> Result<work::Report> {
    match (&request.action, prepared) {
        (Action::Measure(Measure::Unknowns { unknowns, kind }), Prepared::Number) => measure::number(*kind, *unknowns),
        (Action::Submit(_) | Action::Again { .. }, Prepared::Submit(batch)) => {
            publish::publish(db, by, request, batch, state, inputs)
        }
        _ => Err("The prepared work does not match this request.".into()),
    }
}
