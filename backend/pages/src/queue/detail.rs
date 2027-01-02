use super::controls::{self, Location};
use super::list::{Data, Entry};
use super::{Look, Memory, machine_name};
use crate::shared::{Fact, Remark, Tone};
use comsolq_shared::queue::{Job, JobState, Priority};
use comsolq_shared::words;

use super::{Detail, Facts, Param, Runs, Tile};

pub(super) fn view(memory: &Memory, data: &Data, entry: &Entry) -> Detail {
    if !entry.is_batch() {
        return Detail {
            runs: None,
            facts: Some(facts(memory, data, entry.jobs[0], "Parameters".into())),
            controls: controls::view(data, &entry.jobs, Some(entry.id), Location::Detail),
        };
    }
    let picked = entry.jobs.iter().find(|j| memory.run.as_ref() == Some(&j.id));
    Detail {
        runs: Some(runs(memory, entry)),
        facts: picked.map(|job| facts(memory, data, job, format!("Parameters of {}", job.id))),
        controls: match picked {
            Some(job) => controls::view(data, &[*job], Some(&job.id), Location::Run),
            None => controls::view(data, &entry.jobs, Some(entry.id), Location::Detail),
        },
    }
}

fn runs(memory: &Memory, entry: &Entry) -> Runs {
    let names: Vec<&str> = entry.jobs[0].own.iter().map(|(name, _)| name.as_str()).collect();
    let values = |i: usize| {
        let mut all: Vec<String> = Vec::new();
        for (_, value) in entry.jobs.iter().filter_map(|j| j.own.get(i)) {
            if !all.contains(value) {
                all.push(value.clone());
            }
        }
        all
    };
    let (sides, columns) = if names.len() == 2 { (values(0), values(1)) } else { (vec![], vec![]) };
    let table = !columns.is_empty() && sides.len() * columns.len() == entry.jobs.len();
    Runs {
        corner: if table { names.join(" \\ ") } else { String::new() },
        columns: if table { columns } else { vec![] },
        sides: if table { sides } else { vec![] },
        tiles: entry
            .jobs
            .iter()
            .map(|job| Tile {
                run: job.id.clone(),
                name: words::listed(job.own.iter().map(|(_, value)| value)),
                text: tile_text(job),
                look: Look::of(job),
                percent: job.percent,
                warned: !job.warning.is_empty(),
                picked: memory.run.as_ref() == Some(&job.id),
            })
            .collect(),
    }
}

fn tile_text(job: &Job) -> String {
    match (Look::of(job), job.start) {
        (Look::Running, _) if job.percent == 0 && !job.stage.is_empty() => job.stage.clone(),
        (Look::Running, _) => format!("{}%", job.percent),
        (Look::Done, Some(start)) => words::span(job.ended_at.unwrap_or(start) - start),
        (Look::Waiting, _) => Look::Waiting.label().into(),
        (look, _) => look.word().into(),
    }
}

pub(super) fn progress(job: &Job) -> String {
    if !job.stage.is_empty() {
        return job.stage.clone();
    }
    if job.step.word.is_empty() {
        return format!("{}%", job.percent);
    }
    let done = job.step.done.saturating_add(u32::from(job.is_active()));
    match job.step.total {
        Some(total) => format!("{} {} of {total}", job.step.word, done.min(total)),
        None => format!("{} {done}", job.step.word),
    }
}

pub(super) fn memory_facts(page: &Memory, state: &comsolq_shared::State, job: &Job) -> Vec<Fact> {
    let fact = |name: &str, value: Option<f64>| Fact {
        name: name.into(),
        value: value.map_or_else(|| "Unavailable".into(), words::gb),
    };
    let mut requested = fact("RAM requested", job.set.memory.map(f64::from));
    if job.set.memory.is_none() {
        requested.value = "Auto".into();
    }
    let mut facts = vec![requested];
    if !job.is_waiting() {
        let details = page.reports.details(job);
        facts.push(fact("RAM at start", details.and_then(|d| d.initial_memory)));
        facts.push(fact("RAM booked", job.memory.map(f64::from)));
        if job.is_active() {
            let usage = job.in_use.as_ref().filter(|_| super::last_seen(state, job).is_none());
            facts.push(fact("Live RAM", usage.map(|u| u.memory)));
            facts.push(fact("Live Commit", usage.and_then(|u| u.commit)));
        }
        facts.push(fact("Peak RAM", details.and_then(|d| d.peak)));
        facts.push(fact("Peak Commit", details.and_then(|d| d.peak_commit)));
    }
    facts
}

pub(super) fn retry_fact(job: &Job) -> Fact {
    let value = if job.retries == 0 { "Off".into() } else { format!("{}/{}", job.retries_used, job.retries) };
    Fact { name: "Retry".into(), value }
}

fn facts(page: &Memory, data: &Data, job: &Job, title: String) -> Facts {
    let state = data.state;
    let details = page.reports.details(job);
    let archived = !data.live.contains(job.id.as_str());
    let fact = |name: &str, value: String| Fact { name: name.into(), value };
    let ran = !job.is_waiting() && job.start.is_some();
    let last_seen = super::last_seen(state, job);
    let mut run = vec![
        fact("File", job.file.clone()),
        fact("Project", job.project.clone()),
        fact(
            if job.is_waiting() { "Target computer" } else { "Computer" },
            match &job.machine {
                _ if job.is_waiting() => super::list::target(state, job),
                Some(id) => words::listed([
                    machine_name(state, id),
                    job.cores.map_or(String::new(), |n| words::plural(n, "core")),
                    if !archived && job.gpu { "GPU".into() } else { String::new() },
                ]),
                None => "Unassigned".into(),
            },
        ),
        match job.start {
            Some(start) if ran => fact("Started", words::moment(start, state.now)),
            _ => fact("Status", Look::of(job).label().into()),
        },
        fact("Priority", super::list::priority(job.priority).into()),
        retry_fact(job),
    ];
    run.extend(memory_facts(page, state, job));
    if ran {
        let cap = details.and_then(|d| d.commit_cap);
        run.push(fact("Commit cap", cap.map_or_else(|| "Unavailable".into(), words::gb)));
    }
    if let Some(python) = details.and_then(|d| d.python.as_ref()) {
        run.push(fact("Environment", python.environment.clone()));
        for (name, values) in [("Requires", &python.requires), ("Inputs", &python.inputs), ("Outputs", &python.outputs)]
        {
            if !values.is_empty() {
                run.push(fact(name, values.join(", ")));
            }
        }
    }
    if let Some(experiment) = &job.experiment {
        run.push(fact("Experiment", experiment.display_id.clone()));
        run.push(fact("Job", job.id.clone()));
        if job.attempts > 0 {
            run.push(fact("Attempt", job.attempts.to_string()));
        }
    }
    if let Some(seen) = last_seen {
        run.push(fact("Last seen", words::stamp(seen)));
    }
    if ran {
        run.push(if archived { fact("Status", Look::of(job).word().into()) } else { fact("Progress", progress(job)) });
    }
    if let (Look::Done, Some(kept)) = (Look::of(job), job.keep_model) {
        run.push(fact("Solved model", if kept { "kept" } else { "not kept" }.into()));
    }
    let peak = details.and_then(|d| d.peak).map(words::gb);
    if let Some(note) = details.and_then(|d| d.note.as_ref()).filter(|note| **note != job.why) {
        run.push(fact("Note", note.clone()));
    }
    run.push(fact(
        "Agent",
        match job.told_at {
            Some(at) => format!("{} told {}", job.agent, words::moment(at, state.now)),
            None if archived => job.agent.clone(),
            None => format!(
                "{} is told {}",
                job.agent,
                if job.batch.is_some() { "when all runs have ended" } else { "at the end" }
            ),
        },
    ));
    let mut remark = [(&job.error, Tone::Bad), (&job.warning, Tone::Warn), (&job.why, Tone::Plain)]
        .into_iter()
        .find(|(text, _)| !text.is_empty())
        .map(|(text, tone)| Remark { text: text.clone(), tone });
    if job.is_waiting() && job.priority == Priority::Cutoff {
        let note = remark.get_or_insert_with(|| Remark { text: String::new(), tone: Tone::Warn });
        if note.tone == Tone::Plain {
            note.tone = Tone::Warn;
        }
        if !note.text.is_empty() {
            note.text.push(' ');
        }
        note.text.push_str(&super::list::cutoff_notice(state, job));
    }
    if !job.holds.is_empty() {
        let note = remark.get_or_insert_with(|| Remark { text: String::new(), tone: Tone::Plain });
        for hold in &job.holds {
            if !note.text.is_empty() {
                note.text.push('\n');
            }
            note.text.push_str(&hold.detail(state));
        }
    }
    let mut events = details.map(|d| d.events.clone()).unwrap_or_default();
    if events.is_empty() {
        if let Some(start) = job.start.filter(|_| ran) {
            events.push(format!("Started · {}", words::stamp(start)));
        }
        let status = if job.state == JobState::Stopping { "Stopping" } else { Look::of(job).label() };
        events.push(match job.ended_at {
            Some(end) => format!("{status} · {}", words::stamp(end)),
            None if job.is_active() => format!("{status} · {}%", job.percent),
            None => status.into(),
        });
    }
    Facts {
        title,
        params: job
            .params
            .iter()
            .map(|(name, value)| Param { name: name.clone(), value: value.clone(), varies: false })
            .collect(),
        run,
        remark,
        peak,
        solver: details.and_then(|d| d.solver.clone()),
        log: details.map_or(&job.log, |d| &d.log).join("\n"),
        events,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::example::Example;
    use crate::shared::Next;
    use comsolq_shared::work::{Action, Report};
    use comsolq_shared::{Answer, Request};
    use serde_json::json;

    #[test]
    fn waiting_details_show_the_summary_and_each_failed_option() {
        let state = Example::load().state;
        let mut page = Memory::default();
        page.choose("J145".into(), &state);
        let job = state.jobs.iter().find(|job| job.id == "J145").unwrap();
        assert!(job.holds.len() > 1);
        let row = page.inspect(&state).0.into_iter().find(|row| row.id == job.id).unwrap();
        let facts = row.detail.unwrap().facts.unwrap();
        let note = facts.remark.unwrap().text;
        let mut lines = note.lines();
        assert_eq!(lines.next(), Some(job.why.as_str()));
        assert!(lines.eq(job.holds.iter().map(|hold| hold.detail(&state))));
    }

    #[test]
    fn solver_details_only_belong_to_the_requested_job() {
        let state = Example::load().state;
        let mut page = Memory::default();
        let Next::Ask(request) = page.choose("J141".into(), &state) else { panic!() };
        let Request::Work(work) = &request else { panic!() };
        assert!(matches!(work.action, Action::Show { lines: Some(512), .. }));
        let log = ["script.log", "[samples] 15 in 200 ms", "[samples] 33 in 500 ms", "[samples] 60 in 900 ms"];
        let data = json!({"jobs":[{"id":"J141", "log":log, "peakMemory":5.4, "events":["Running","Started"]}]});
        let answer = Answer::Report(Box::new(Report { message: String::new(), data, code: 0, undo: None }));
        assert!(page.answered(&request, &answer));
        let selected = |page: &mut Memory| page.view(&state).selected.unwrap().detail.unwrap().facts.unwrap();
        let first = selected(&mut page);
        assert_eq!(first.peak.as_deref(), Some("5.4 GB"));
        assert_eq!(first.solver.unwrap().samples, "60");
        assert_eq!(first.events, ["Started", "Running"]);
        assert_eq!(first.log, log.join("\n"));
        page.choose("J144".into(), &state);
        let second = selected(&mut page);
        assert!(second.solver.is_none() && second.peak.is_none());
        assert!(!second.events.is_empty());
    }
}
