//! Resolve batch history and take all requested totals in one turn of the queue.
use crate::operations;
use crate::shared::Result;
use comsolq_engine::schedule::{Inputs, forecast};
use comsolq_shared::queue::RunCounts;
use comsolq_shared::queue::progress::{Finish, Progress, Scope, Totals, has_project, saved, summary};
use comsolq_shared::work::{Report, valid_job_id};
use comsolq_shared::{Answer, State};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn report(db: &Connection, state: &State, inputs: &Inputs, scope: &Scope, eta: bool) -> Result<Answer> {
    let ends = if eta { forecast(state, inputs) } else { HashMap::new() };
    let (message, data) = match scope {
        Scope::AllProjects => {
            let projects = projects(state, &ends, eta);
            (projects.iter().map(Progress::text).collect::<Vec<_>>().join("\n"), json!(projects))
        }
        Scope::Batch(id) => {
            if !valid_job_id(id) || id.contains('.') {
                return Err("Use a submission number such as J142 for --batch.".into());
            }
            let (project, history, members) = batch(db, id)?;
            let mut totals = Totals::new(Some(history));
            for job in state.jobs.iter().filter(|j| members.contains(&j.id)) {
                totals.add(state, job, ends.get(job.id.as_str()).copied());
            }
            output(totals.finish(state, Some(&project), Some(id), eta))
        }
        Scope::All | Scope::Project(_) => {
            let project = if let Scope::Project(name) = scope {
                if !has_project(state, name) {
                    return Err(format!("No project named {name}.").into());
                }
                Some(name.as_str())
            } else {
                None
            };
            output(summary(state, project, eta.then_some(&ends)))
        }
    };
    Ok(Answer::Report(Box::new(Report { message, data, code: 0, undo: None })))
}

fn output(progress: Progress) -> (String, Value) {
    (progress.text(), json!(progress))
}

fn projects<'a>(state: &'a State, ends: &HashMap<&str, Finish>, eta: bool) -> Vec<Progress<'a>> {
    let mut groups = BTreeMap::<&str, Totals>::new();
    for name in state.projects.iter().chain(state.project_counts.keys()).chain(state.folders.iter().map(|f| &f.project))
    {
        groups.entry(name).or_insert_with(|| Totals::new(saved(state, Some(name))));
    }
    for job in &state.jobs {
        groups.entry(&job.project).or_default().add(state, job, ends.get(job.id.as_str()).copied());
    }
    groups.into_iter().map(|(name, totals)| totals.finish(state, Some(name), None, eta)).collect()
}

fn batch(db: &Connection, id: &str) -> Result<(String, RunCounts, HashSet<String>)> {
    // Follow replacements exactly as show and wait do. An old batch can be absent from State.
    let ids = operations::members(db, id)?;
    let (name, done, failed, stopped): (String, i64, i64, i64) = db
        .prepare_cached(
            "SELECT s.project, sum(j.state='done'), sum(j.state='failed'), sum(j.state='stopped')
             FROM json_each(?) ids JOIN job j ON j.id=ids.value JOIN submission s ON s.id=j.submission_id
             GROUP BY s.project",
        )?
        .query_row([serde_json::to_string(&ids)?], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
    let counts = RunCounts { done: done.try_into()?, failed: failed.try_into()?, stopped: stopped.try_into()? };
    Ok((name, counts, ids.into_iter().collect()))
}

#[test]
fn saved_batches_and_history_only_projects_do_not_need_live_rows() -> Result<()> {
    let db = crate::shared::example::database();
    let mut state = State { now: 123., ..State::default() };
    state.project_counts.insert("layer-stack".into(), RunCounts { done: 125, failed: 0, stopped: 0 });
    let inputs = Inputs::default();
    let get = |scope| -> Result<Value> {
        let Answer::Report(answer) = report(&db, &state, &inputs, &scope, true)? else { panic!() };
        Ok(answer.data)
    };
    let item = get(Scope::Batch("J1".into()))?;
    assert_eq!(item["project"], "fan-noise");
    assert_eq!(item["batch"], "J1");
    assert_eq!(item["percent"], 100.);
    assert_eq!(item["remainingSeconds"], 0);
    assert_eq!(item["etaStatus"], "finished");
    assert!(item["estimatedFinishAt"].is_null());
    assert!(get(Scope::Batch("J999".into())).is_err());
    let groups = get(Scope::AllProjects)?;
    assert_eq!(groups[0]["project"], "layer-stack");
    assert_eq!(groups[0]["done"], 125);
    assert_eq!(groups[0], get(Scope::Project("layer-stack".into()))?);
    Ok(())
}
