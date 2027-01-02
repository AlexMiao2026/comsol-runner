mod commands;
mod progress;
mod timeline;
mod watch;
#[cfg(test)]
pub(crate) use commands::submission;
pub use commands::{change, inbox, measure, move_jobs, pause, show, stop, submit, wait};
pub use progress::progress;
pub use timeline::timeline;
pub use watch::watch;

use crate::shared::{Args, Failure, Output, Runner, table};
use comsolq_pages::queue::{Look, Memory, QueueIntent, QueueView, Row};
use comsolq_shared::State;
use comsolq_shared::work::Action;
use std::collections::HashSet;

const STATES: [Look; 6] = [Look::Running, Look::Waiting, Look::Paused, Look::Done, Look::Failed, Look::Stopped];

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
    let experiment = crate::experiments::selector(&mut args)?;
    if search.is_some() && experiment.is_some() {
        return Err(Failure::refused("Choose --search or an experiment filter."));
    }
    if args.flag("--ended") {
        let last_seconds = args.seconds("--last")?;
        args.done()?;
        let project = if mine { Some(runner.context.project.clone()) } else { project };
        let search = search.or_else(|| experiment.map(|id| format!("experiment:{id}")));
        return runner.work(Action::History { before: None, last_seconds, project, state, search });
    }
    filters.extend(project.map(|name| QueueIntent::Project { name }));
    filters.extend(search.map(|text| QueueIntent::Find { text }));
    args.done()?;
    let mut state = runner.list_state(mine)?;
    if let Some(id) = &experiment {
        select_experiment(&mut state, id);
    }
    if runner.json {
        return Ok(Output::success(as_json(state, filters)));
    }
    let only_open = filters.is_empty() && experiment.is_none();
    let mut page = view(&state, filters);
    if experiment.is_some() {
        page.rows.sort_by(|a, b| comsolq_shared::experiment::compare_display(&a.display_id, &b.display_id));
    }
    Ok(Output::success(text(&page, only_open)))
}

fn select_experiment(state: &mut State, selector: &str) {
    state.jobs.retain(|job| job.experiment.as_ref().is_some_and(|id| id.matches(selector)));
    state.jobs.sort_by(|a, b| a.experiment.cmp(&b.experiment));
    retain_batches(state);
}

fn retain_batches(state: &mut State) {
    let batches: HashSet<_> = state.jobs.iter().filter_map(|job| job.batch.as_deref()).collect();
    state.batches.retain(|batch| batches.contains(batch.id.as_str()));
}

fn as_json(mut state: State, filters: Vec<QueueIntent>) -> String {
    if !filters.is_empty() {
        let shown: HashSet<_> = view(&state, filters).rows.into_iter().map(|row| row.id).collect();
        state.jobs.retain(|job| shown.contains(&job.id) || shown.contains(job.submission()));
        retain_batches(&mut state);
    }
    // --mine may already have narrowed the queue before the other filters.
    let ids: HashSet<_> = state.jobs.iter().map(|job| &job.id).collect();
    state.next_up.retain(|next| ids.contains(&next.id));
    #[derive(serde::Serialize)]
    struct ListedJob<'a> {
        #[serde(flatten)]
        job: &'a comsolq_shared::queue::Job,
        runtime: &'static str,
    }
    let jobs: Vec<_> = state.jobs.iter().map(|job| ListedJob { job, runtime: job.runtime() }).collect();
    serde_json::json!({
        "now": state.now, "paused": state.paused, "projects": state.projects,
        "batches": state.batches, "jobs": jobs, "nextUp": state.next_up,
    })
    .to_string()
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
        crate::experiments::label(&row.display_id, &row.id),
        row.name.clone(),
        row.runtime.clone(),
        [row.file.clone()].into_iter().chain(params).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" "),
        row.priority.clone(),
        format!("{}, CPU {}, RAM {}, GPU {}", row.machine, row.cores, row.memory, row.gpu_text),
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

    pub(super) fn example() -> State {
        let mut example: Value = serde_json::from_str(include_str!("../../../pages/example/afternoon.json")).unwrap();
        serde_json::from_value(example["state"].take()).unwrap()
    }

    #[test]
    fn numbered_batch_members_filter_individually_and_sort_numerically() {
        use comsolq_shared::experiment::Experiment;
        let mut state = example();
        // The shared preview also contains independent runs from the same round.
        for job in &mut state.jobs {
            job.experiment = None;
        }
        for (index, set) in [10, 2, 20].into_iter().enumerate() {
            let id = format!("J142.{}", index + 1);
            let job = state.jobs.iter_mut().find(|job| job.id == id).unwrap();
            job.experiment = Some(Experiment::new("FN".into(), 8, 1, set, None, None, Some("W".into())));
        }
        let mut args = Args::new(["--project-code", "fn", "--round", "8", "--task", "1"].map(str::to_owned).into());
        let selector = crate::experiments::selector(&mut args).unwrap().unwrap();
        args.done().unwrap();
        assert_eq!(selector, "FN8.1");
        select_experiment(&mut state, &selector);
        assert_eq!(state.jobs.iter().map(|job| job.id.as_str()).collect::<Vec<_>>(), ["J142.2", "J142.1", "J142.3"]);
        select_experiment(&mut state, "fn8.1.2-w");
        let page = view(&state, vec![]);
        assert!(text(&page, false).contains("FN8.1.2-W (J142.2)"));
        let result: Value =
            serde_json::from_str(&as_json(state, vec![QueueIntent::Find { text: "FN8.1.2".into() }])).unwrap();
        assert_eq!(result["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(result["jobs"][0]["experiment"]["displayId"], "FN8.1.2-W");
        assert_eq!(result["batches"][0]["id"], "J142");
    }

    #[test]
    fn overall_progress_includes_older_runs_once_and_weights_each_batch_member_equally() {
        use super::progress::Scope;
        use comsolq_shared::queue::RunCounts;

        let all = Scope::parse(Args::new(vec![])).unwrap();
        let project = Scope::parse(Args::new(vec!["--project".into(), "fan-noise".into()])).unwrap();
        assert_eq!(json!(all.progress(&State::default()))["percent"], Value::Null);
        assert!(project.check(&State::default()).is_err());
        assert!(Scope::parse(Args::new(vec!["--project".into()])).is_err());

        let mut state = example();
        state.jobs.retain(|j| matches!(j.id.as_str(), "J142.1" | "J142.13" | "J142.14" | "J144"));
        state.run_counts = Some(RunCounts { done: 100, failed: 2, stopped: 1 });
        state.project_counts.insert("fan-noise".into(), RunCounts { done: 1, failed: 1, stopped: 0 });
        for job in &mut state.jobs {
            match job.id.as_str() {
                "J142.1" => job.state = JobState::Done,
                "J142.13" => job.percent = 50,
                "J142.14" => job.paused = true,
                "J144" => {
                    job.state = JobState::Stopping;
                    job.percent = 25;
                }
                _ => unreachable!(),
            }
        }
        let summary = json!(all.progress(&state));
        assert_eq!(summary["total"], 106);
        assert_eq!(summary["remaining"], 3);
        assert_eq!(summary["stopping"], 1);
        assert_eq!(summary["percent"], 95.04);
        assert_eq!(
            json!(project.progress(&state)),
            json!({
                "now": state.now, "project": "fan-noise", "queuePaused": state.paused, "total": 4,
                "remaining": 2, "percent": 37.5, "done": 1, "failed": 1, "stopped": 0,
                "running": 1, "stopping": 0, "offline": 0, "waiting": 0, "paused": 1
            })
        );
        state.jobs.clear();
        state.projects.clear();
        project.check(&state).unwrap();
        assert_eq!(json!(project.progress(&state))["percent"], 50.);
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
        for word in ["High", "CPU 12", "RAM Auto ~16 GB", "GPU Auto", "Next up Mac"] {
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
        let mut state = example();
        state.jobs[0].file = "fan.py".into();
        state.jobs[1].file = "Fan.java".into();
        let output = text(&view(&state, vec![]), false);
        assert!(output.contains("Python") && output.contains("COMSOL"), "{output}");
        let mut result: Value = serde_json::from_str(&as_json(state.clone(), vec![])).unwrap();
        assert_eq!(result["jobs"][0]["runtime"], "python");
        assert_eq!(result["jobs"][1]["runtime"], "comsol");
        for job in result["jobs"].as_array_mut().unwrap() {
            job.as_object_mut().unwrap().remove("runtime").unwrap();
        }
        assert_eq!(
            result,
            json!({
                "now": state.now, "paused": state.paused, "projects": state.projects,
                "batches": state.batches, "jobs": state.jobs, "nextUp": state.next_up,
            })
        );
    }
}
