//! An afternoon that never happened. `design/export-example.mjs` takes it from the simulated engine of the design.

use comsolq_shared::files::{self, Inside};
use comsolq_shared::work::{Action, Report};
use comsolq_shared::{Answer, Request, State};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

pub(crate) const READ_ONLY: &str = "This is an example. Nothing changes in it.";

#[derive(Deserialize)]
pub(crate) struct Example {
    pub state: State,
    /// The files in each folder.
    inside: HashMap<String, Vec<Inside>>,
}

impl Example {
    pub fn load() -> Self {
        serde_json::from_str(include_str!("../example/afternoon.json"))
            .expect("the example has the fields of the state")
    }

    pub fn answer(&self, request: &Request) -> Answer {
        match request {
            Request::Files(files::Request::Inside { folder }) => {
                Answer::Inside { files: self.inside.get(folder).cloned().unwrap_or_default(), folder: folder.clone() }
            }
            Request::Files(files::Request::Index { folders }) => Answer::Index(
                folders
                    .iter()
                    .map(|query| {
                        let files = self
                            .inside
                            .get(&query.id)
                            .into_iter()
                            .flatten()
                            .filter(|file| query.accepts(file))
                            .cloned()
                            .collect();
                        (query.id.clone(), files)
                    })
                    .collect(),
            ),
            Request::Work(work) => match &work.action {
                Action::Show { jobs, lines: Some(lines), follow: false } => {
                    let [id] = jobs.as_slice() else { return Answer::refused(READ_ONLY) };
                    let Some(job) = self.state.jobs.iter().find(|job| job.id == *id) else {
                        return Answer::refused("This job is missing from the example.");
                    };
                    let tail = &job.log[job.log.len().saturating_sub(*lines as usize)..];
                    report(json!([{"id": id, "log": tail, "events": []}]))
                }
                // Every job in the example is already in its live list.
                Action::History { .. } => report(json!([])),
                _ => Answer::refused(READ_ONLY),
            },
            _ => Answer::refused(READ_ONLY),
        }
    }
}

fn report(jobs: serde_json::Value) -> Answer {
    Answer::Report(Box::new(Report { message: String::new(), data: json!({"jobs": jobs}), code: 0, undo: None }))
}
