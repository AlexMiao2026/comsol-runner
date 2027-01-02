//! A single line for the selected Queen row. A batch clip describes only its own run.

use super::{Memory, Param, Row, detail, timeline};
use crate::shared::Fact;
use comsolq_shared::{State, words};

fn fact(name: &str, value: impl Into<String>) -> Fact {
    Fact { name: name.into(), value: value.into() }
}

fn parameters(params: &[Param]) -> String {
    params
        .iter()
        .filter(|p| !p.name.is_empty())
        .take(2)
        .map(|p| format!("{}={}", p.name, p.value))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn facts(page: &Memory, state: &State, row: &Row, id: &str) -> Vec<Fact> {
    if row.archive {
        let Some(run) = page.timeline.records(state).iter().find(|r| timeline::job_key(r) == id) else {
            return vec![];
        };
        let mut facts =
            vec![fact("Peak RAM", "—"), fact("Project", &run.project), fact("Runtime", super::recorded_runtime(run))];
        if !run.source.is_empty() {
            facts.push(fact("Source", &run.source));
        }
        return facts;
    }
    let Some(job) = page.jobs(state).find(|j| j.id == id) else {
        let mut facts = vec![
            fact("File", &row.subtitle),
            fact("Batch", &row.progress.text),
            fact("Request", format!("CPU {} · RAM {}", row.cores, row.memory)),
        ];
        let params = parameters(&row.params);
        if !params.is_empty() {
            facts.push(fact("Parameters", params));
        }
        return facts;
    };
    let details = row.detail.as_ref().and_then(|d| d.facts.as_ref());
    let mut facts = vec![fact("File", &job.file)];
    if job.is_waiting() {
        if row.id != id {
            facts.push(fact("Run", id));
        }
        let cpu = job.set.cores.map_or_else(|| "Auto".into(), |n| n.to_string());
        let ram = job.set.memory.map_or_else(|| "Auto".into(), |n| format!("{n} GB"));
        facts.push(fact("Request", format!("CPU {cpu} · RAM {ram}")));
    } else {
        let peak = details.and_then(|f| f.peak.as_deref()).unwrap_or("—");
        facts.push(fact("Peak RAM", peak));
        if job.is_active() {
            if let Some(seen) = super::last_seen(state, job) {
                facts.push(fact("Last seen", words::stamp(seen)));
            } else if let Some(usage) = &job.in_use {
                facts.push(fact("Live RAM", words::gb(usage.memory)));
            }
            facts.push(fact("Progress", detail::progress(job)));
        }
    }
    if let Some(note) = [&job.error, &job.warning, &job.why].into_iter().find(|s| !s.is_empty()) {
        facts.push(fact("Note", note));
    }
    if facts.len() < 5
        && let Some(details) = details
        && !details.params.is_empty()
    {
        facts.push(fact("Parameters", parameters(&details.params)));
    }
    if facts.len() < 5 {
        facts.push(fact("Runtime", super::runtime(job.is_python())));
    }
    if facts.len() < 5 {
        facts.push(fact("Project", &job.project));
    }
    facts
}
