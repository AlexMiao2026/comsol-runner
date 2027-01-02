//! One row per ended run. A matching local job supplies logs, files and actions.

use super::list::{self, Data, Entry};
use super::{Detail, Facts, Look, Memory, Part, Progress, Row, job_hue, timeline};
use crate::shared::{Fact, System};
use comsolq_shared::queue::RunRecord;
use comsolq_shared::{State, words};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

pub(super) fn rows(page: &Memory, data: &Data, filter: bool) -> Vec<Row> {
    let state = data.state;
    let mut local: HashMap<_, _> = page.jobs(state).filter(|job| job.is_ended()).map(|job| (&job.id, job)).collect();
    let mut seen = HashSet::new();
    let mut ended = Vec::new();
    let selected = page.selected_id().and_then(|id| page.chart.runs.iter().find(|run| timeline::job_key(run) == id));
    for run in page.timeline.records(state).iter().chain(selected) {
        if !seen.insert((&run.source, &run.id)) {
            continue;
        }
        if run.source.is_empty()
            && let Some(job) = local.remove(&run.id)
        {
            if !filter || page.list_filters.matches_job(state, job) || page.list_filters.matches_record(run) {
                let mut row = list::row(page, data, &Entry::single(job), None);
                row.system = recorded_system(run).or(row.system);
                if !run.machine_name.is_empty() && state.machine(&run.machine).is_none() {
                    row.machine.clone_from(&run.machine_name);
                }
                ended.push((run.end_ms, row));
            }
        } else if !filter || page.list_filters.matches_record(run) {
            ended.push((run.end_ms, archive(page, state, run)));
        }
    }
    // The engine keeps whole local batches, even if only their latest run fits on the first history page.
    for job in
        page.jobs(state).filter(|j| local.contains_key(&j.id) && (!filter || page.list_filters.matches_job(state, j)))
    {
        let end = (job.ended_at.unwrap_or_default() * 1000.0).round() as i64;
        ended.push((end, list::row(page, data, &Entry::single(job), None)));
    }
    ended.sort_by_key(|(end, _)| Reverse(*end));
    ended.into_iter().map(|(_, row)| row).collect()
}

fn recorded_system(run: &RunRecord) -> Option<System> {
    run.system.as_deref().filter(|name| !name.is_empty()).map(System::of)
}

fn archive(page: &Memory, state: &State, run: &RunRecord) -> Row {
    let id = timeline::job_key(run);
    let look = Look::from_state(run.state);
    let runtime = super::recorded_runtime(run);
    let about = run
        .experiment
        .iter()
        .map(|e| e.display_id.as_str())
        .chain([run.id.as_str(), &run.source, &run.project, runtime])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let priority = run.priority.map_or("Unknown", list::priority);
    let cores = run.cores.map_or_else(|| "—".into(), |n| words::plural(n, "core"));
    let end = run.end_ms as f64 / 1000.0;
    let duration = run
        .start_ms
        .map_or_else(|| "did not start".into(), |start| format!("took {}", timeline::duration(run.end_ms - start)));
    let detail = (page.selected_id() == Some(&id)).then(|| {
        let fact = |name: &str, value: String| Fact { name: name.into(), value };
        let facts = vec![
            fact("Computer", run.machine_name.clone()),
            fact("Priority", priority.into()),
            fact("Started", run.start_ms.map_or_else(|| "Did not start".into(), |ms| words::stamp(ms as f64 / 1000.0))),
            fact("Ended", words::stamp(end)),
            fact("Result", format!("{} · {duration}", look.word())),
        ];
        Detail {
            runs: None,
            facts: Some(Facts {
                title: about.clone(),
                params: vec![],
                run: facts,
                remark: None,
                peak: None,
                solver: None,
                log: String::new(),
                events: vec![],
            }),
            controls: Default::default(),
        }
    });
    let status = match look {
        Look::Done => "Done",
        Look::Failed => "Failed",
        _ => "Stopped",
    };
    let (started, ended, elapsed, time_hint) =
        list::times(run.start_ms.map(|ms| ms as f64 / 1000.0), Some(end), state.now, false);
    Row {
        id,
        display_id: run.display_id().into(),
        experiment_group: super::experiment_group(run.experiment.as_ref()),
        project: run.project.clone(),
        runtime: runtime.into(),
        subtitle: format!("{runtime} · {}", if run.source.is_empty() { &run.project } else { &run.source }),
        name: run.name.clone(),
        about,
        hue: job_hue(&run.id),
        look,
        place: None,
        ticked: None,
        movable: false,
        archive: true,
        resume: String::new(),
        controls: Default::default(),
        file: String::new(),
        params: vec![],
        machine: run.machine_name.clone(),
        system: recorded_system(run),
        last_seen: false,
        cores,
        memory: "—".into(),
        gpu_text: "—".into(),
        started,
        ended,
        elapsed,
        time_hint,
        status: status.into(),
        next_up: "—".into(),
        next_hint: String::new(),
        boundary: false,
        priority: priority.into(),
        priority_hue: list::priority_hue(run.priority),
        progress: Progress {
            parts: vec![Part { look, runs: 1, percent: if look == Look::Done { 100 } else { 0 } }],
            percent: String::new(),
            text: format!("{status} {}", words::moment(end, state.now)),
            more: duration,
            remark: None,
        },
        preview: vec![],
        detail,
    }
}
