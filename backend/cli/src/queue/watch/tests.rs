use super::*;
use crate::queue::tests::example;
use comsolq_shared::updates::Pulse;
use serde_json::{Value, json};

fn pulse(before: &State, after: &State) -> Answer {
    Answer::Pulse(Box::new(Pulse::between(before, after).unwrap()))
}

#[test]
fn snapshot_then_only_changes_in_the_selected_project() {
    let scope = Scope::parse(Args::new(vec!["--project".into(), "fan-noise".into()])).unwrap();
    let mut current = None;
    let mut state = example();
    state.jobs.retain(|j| j.id == "J141" || j.id == "J144");
    state.jobs.sort_by_key(|j| j.id.clone());
    let snapshot = Answer::State(Box::new(state.clone()));
    let frame = update(&scope, &mut current, snapshot).unwrap().unwrap();
    let mut output = Vec::new();
    write(&frame, &mut output, true).unwrap();
    assert_eq!(output.iter().filter(|&&b| b == b'\n').count(), 1);
    let value: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(value["type"], "snapshot");
    assert_eq!(value["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(value["jobs"][0]["id"], "J141");
    assert_eq!(value["progress"], json!(scope.progress(&state)));

    state.now += 2.;
    state.jobs[0].end = Some(state.now + 15.);
    state.jobs[1].percent += 1;
    let change = pulse(current.as_ref().unwrap(), &state);
    assert!(update(&scope, &mut current, change).unwrap().is_none());
    state.jobs[0].percent += 1;
    let change = pulse(current.as_ref().unwrap(), &state);
    let frame = update(&scope, &mut current, change).unwrap().unwrap();
    assert_eq!(frame.kind, "update");
    assert_eq!(frame.jobs[0].percent, state.jobs[0].percent);
    assert_eq!(json!(frame.progress), json!(scope.progress(&state)));

    state.machines.iter_mut().find(|m| m.id == "win").unwrap().online = false;
    let change = pulse(current.as_ref().unwrap(), &state);
    let frame = update(&scope, &mut current, change).unwrap().unwrap();
    assert!(frame.jobs[0].offline);
    assert_eq!(json!(frame.progress)["offline"], 1);
    assert!(update(&scope, &mut current, Answer::State(Box::new(state))).unwrap().is_none());
}

#[test]
fn a_reused_position_and_a_new_snapshot_reconcile_by_id() {
    let scope = Scope::parse(Args::new(vec![])).unwrap();
    let mut current = None;
    let mut state = example();
    state.jobs.retain(|j| j.id == "J141");
    let change = pulse(&state, &state);
    assert!(update(&scope, &mut current, change).is_err());
    update(&scope, &mut current, Answer::State(Box::new(state.clone()))).unwrap();
    state.jobs[0].id = "J300".into();
    let change = pulse(current.as_ref().unwrap(), &state);
    let frame = update(&scope, &mut current, change).unwrap().unwrap();
    assert_eq!(frame.removed, ["J141"]);
    assert_eq!(frame.jobs[0].id, "J300");
    state.paused = !state.paused;
    let frame = update(&scope, &mut current, Answer::State(Box::new(state.clone()))).unwrap().unwrap();
    assert!(frame.jobs.is_empty());
    assert_eq!(json!(frame.progress)["queuePaused"], state.paused);
    state.jobs.clear();
    let frame = update(&scope, &mut current, Answer::State(Box::new(state))).unwrap().unwrap();
    assert_eq!(frame.removed, ["J300"]);
}
