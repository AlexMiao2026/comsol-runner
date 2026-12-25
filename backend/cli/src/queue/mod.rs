//! The commands of the page Queue.

mod commands;
mod timeline;
pub use commands::{change, inbox, measure, move_jobs, pause, show, stop, submit, wait};
pub use timeline::timeline;

use crate::shared::{Args, Failure, Output, Runner, fields, table};
use comsolq_pages::queue::{Look, Memory, QueueIntent, QueueView, Row};
use comsolq_shared::State;
use comsolq_shared::work::Action;
use std::collections::HashSet;

const STATES: [Look; 6] = [Look::Running, Look::Waiting, Look::Paused, Look::Done, Look::Failed, Look::Stopped];

/// What runs and what waits. With a filter also what has ended.
pub fn list(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let mut filters = Vec::new();
    let state = args.value("--state")?;
    if let Some(name) = state.as_deref() {
        let look = STATES.into_iter().find(|look| look.word() == name);
        let look =
            look.ok_or_else(|| Failure::refused(format!("--state is one of {}.", STATES.map(Look::word).join(", "))))?;
        filters.push(QueueIntent::Look { look });
    }
    let (mine, project) = args.project()?;
    let search = args.value("--search")?;
    if args.flag("--ended") {
        let last_seconds = args.seconds("--last")?;
        args.done()?;
        let project = if mine { Some(runner.context.project.clone()) } else { project };
        return runner.work(Action::History { before: None, last_seconds, project, state, search });
    }
    filters.extend(project.map(|name| QueueIntent::Project { name }));
    filters.extend(search.map(|text| QueueIntent::Find { text }));
    args.done()?;
    let state = runner.list_state(mine)?;
    if runner.json {
        return Ok(Output::success(as_json(state, filters)));
    }
    let only_open = filters.is_empty();
    Ok(Output::success(text(&view(&state, filters), only_open)))
}

fn as_json(mut state: State, filters: Vec<QueueIntent>) -> String {
    if !filters.is_empty() {
        let shown: HashSet<_> = view(&state, filters).rows.into_iter().map(|row| row.id).collect();
        state.batches.retain(|batch| shown.contains(&batch.id));
        state.jobs.retain(|job| shown.contains(job.submission()));
    }
    // --mine may already have narrowed the queue before the other filters.
    let ids: HashSet<_> = state.jobs.iter().map(|job| &job.id).collect();
    state.next_up.retain(|next| ids.contains(&next.id));
    fields(&state, &["now", "paused", "projects", "batches", "jobs", "nextUp"])
}

fn view(state: &State, filters: Vec<QueueIntent>) -> QueueView {
    let mut memory = Memory::default();
    for filter in filters.into_iter().chain([QueueIntent::AllEnded]) {
        memory.act(filter, state);
    }
    memory.list(state)
}

fn text(view: &QueueView, only_open: bool) -> String {
    let counts: Vec<String> = view.counts.iter().map(|count| format!("{} {}", count.jobs, count.word)).collect();
    let head = [counts.join(", "), view.finish.clone()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(". ");
    let open = |row: &&Row| !only_open || matches!(row.look, Look::Running | Look::Waiting | Look::Paused);
    let rows: Vec<Vec<String>> = view.rows.iter().filter(open).map(line).collect();
    if rows.is_empty() {
        [head, view.nothing.clone()].join("\n").trim_end().into()
    } else {
        format!("{head}\n{}", table(&rows, &[0]))
    }
}

fn line(row: &Row) -> Vec<String> {
    let progress = &row.progress;
    let params =
        row.params.iter().map(|p| if p.name.is_empty() { p.value.clone() } else { format!("{}={}", p.name, p.value) });
    vec![
        row.place.map_or(String::new(), |n| n.to_string()),
        row.id.clone(),
        row.name.clone(),
        [row.file.clone()].into_iter().chain(params).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" "),
        row.priority.clone(),
        format!("{}, CPU {}, memory {}, GPU {}", row.machine, row.cores, row.memory, row.gpu_text),
        if row.ticked.is_some() { format!("Next up {}", row.next_up) } else { format!("Started {}", row.started) },
        comsolq_shared::words::listed([
            &*progress.percent,
            &progress.text,
            &progress.more,
            progress.remark.as_ref().map_or("", |r| &r.text),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_shared::queue::{Candidate, JobState, Priority};
    use serde_json::{Value, json};

    fn example() -> State {
        let mut example: Value = serde_json::from_str(include_str!("../../../pages/example/afternoon.json")).unwrap();
        serde_json::from_value(example["state"].take()).unwrap()
    }

    #[test]
    fn a_failed_run_selects_the_whole_batch_in_text_and_json() {
        let mut state = example();
        let failed = state.jobs.iter_mut().find(|job| job.id == "J142.1").unwrap();
        failed.state = JobState::Failed;
        failed.error = "Did not converge".into();
        let filters = vec![
            QueueIntent::Look { look: Look::Failed },
            QueueIntent::Project { name: "fan-noise".into() },
            QueueIntent::Find { text: "j142.24".into() },
        ];
        let page = view(&state, filters.clone());
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0].id, "J142");
        assert!(text(&page, false).contains("11 of 24 done"));

        let result: Value = serde_json::from_str(&as_json(state, filters)).unwrap();
        assert_eq!(result["batches"].as_array().unwrap().len(), 1);
        assert_eq!(result["batches"][0]["id"], "J142");
        let jobs = result["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 24);
        assert!(jobs.iter().all(|job| job["batch"] == "J142"));
        assert_eq!(jobs[0]["state"], "failed");
    }

    #[test]
    fn searching_for_one_run_keeps_its_siblings() {
        let filters = vec![QueueIntent::Find { text: "j147.8".into() }];
        let result: Value = serde_json::from_str(&as_json(example(), filters)).unwrap();
        let jobs = result["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 10);
        assert!(jobs.iter().all(|job| job["batch"] == "J147"));
    }

    #[test]
    fn json_can_select_one_ended_job_or_none() {
        let state = example();
        let mut filters = vec![QueueIntent::Look { look: Look::Failed }];
        let result: Value = serde_json::from_str(&as_json(state.clone(), filters.clone())).unwrap();
        assert_eq!(result["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(result["jobs"][0]["id"], "J139");
        assert_eq!(result["batches"], json!([]));

        filters.push(QueueIntent::Project { name: "fan-noise".into() });
        let result: Value = serde_json::from_str(&as_json(state, filters)).unwrap();
        assert_eq!(result["jobs"], json!([]));
        assert_eq!(result["batches"], json!([]));
    }

    #[test]
    fn next_up_uses_only_jobs_still_in_the_filtered_queue() {
        let mut state = example();
        let plan = |id: &str| Candidate { id: id.into(), machine: "mac".into(), cores: 12, memory: 16, gpu: false };
        state.next_up = vec![plan("J145"), plan("J147.2")];
        let filters = vec![QueueIntent::Find { text: "J145".into() }];
        let output = text(&view(&state, filters.clone()), false);
        for word in ["High", "CPU 12", "memory Auto ~16 GB", "GPU Auto", "Next up Mac"] {
            assert!(output.contains(word), "{output}");
        }
        let result: Value = serde_json::from_str(&as_json(state.clone(), filters)).unwrap();
        assert_eq!(result["nextUp"], json!([plan("J145")]));
        state.jobs.retain(|job| job.id == "J147.2");
        let result: Value = serde_json::from_str(&as_json(state, vec![])).unwrap();
        assert_eq!(result["nextUp"], json!([plan("J147.2")]));
    }

    #[test]
    fn moves_accept_only_a_known_priority() {
        let args = |word: &str| Args::new(["J2", "--after", "J1", "--priority", word].map(str::to_owned).into());
        assert!(matches!(move_jobs(args("cutoff")).unwrap(), Action::Move { priority: Some(Priority::Cutoff), .. }));
        assert!(move_jobs(args("urgent")).is_err());
    }

    #[test]
    fn unfiltered_json_keeps_the_whole_queue() {
        let state = example();
        let result: Value = serde_json::from_str(&as_json(state.clone(), vec![])).unwrap();
        assert_eq!(
            result,
            json!({
                "now": state.now, "paused": state.paused, "projects": state.projects,
                "batches": state.batches, "jobs": state.jobs, "nextUp": state.next_up,
            })
        );
    }
}
