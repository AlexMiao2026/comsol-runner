#[test]
fn opening_and_switching_runs_refreshes_log_and_events_without_stale_text() {
    let mut state = Example::load().state;
    let mut page = Memory::default();
    let first = request(page.act(QueueIntent::Open { id: "J142.14".into() }, &state));
    let second = request(page.act(QueueIntent::Pick { run: "J142.13".into() }, &state));
    let result = |id, line| report(json!({"jobs":[{"id":id, "log":[line], "events":["Paused"], "peakMemory":2.4}]}));
    assert!(page.answered(&second, &result("J142.13", "Solving")));
    assert!(page.answered(&first, &result("J142.14", "Do not show")));
    let view = page.view(&state);
    assert!(view.rows.iter().all(|row| row.detail.is_none()));
    let selected = view.selected.unwrap();
    assert_eq!(selected.id, "J142.13");
    assert!(selected.ticked.is_none() && !selected.movable);
    assert_eq!(selected.controls.buttons[0].command, QueueCommand::Stop);
    let facts = selected.detail.unwrap().facts.unwrap();
    assert_eq!(facts.log, "Solving");
    assert_eq!(facts.events, ["Paused"]);
    assert!(facts.run.iter().any(|f| f.name == "Peak memory" && f.value == "2.4 GB"));
    state.now += 2.0;
    assert_eq!(page.refresh(&state), Next::Draw);
    state.jobs.iter_mut().find(|j| j.id == "J142.13").unwrap().percent += 1;
    assert_eq!(request(page.refresh(&state)), second);
    assert_eq!(page.act(QueueIntent::Pick { run: "J142.13".into() }, &state), Next::Draw);
    assert!(page.answered(&second, &Answer::refused("Old log.")));
    assert_eq!(page.refresh(&state), Next::Draw);
}

#[test]
fn history_is_filtered_at_source_and_old_batches_still_open_and_run_again() {
    let state = Example::load().state;
    let mut page = Memory::default();
    page.act(QueueIntent::Find { text: "J100".into() }, &state);
    let query = request(page.act(QueueIntent::AllEnded, &state));
    assert!(
        matches!(action(Next::Ask(query.clone()), false), Action::History { search: Some(text), .. } if text == "J100")
    );
    let old = |id, gap| {
        json!({
            "id":id, "state":"done", "name":"Rings", "file":"Ring.java", "project":"fan-noise", "agent":"Codex",
            "params":{"gap":gap},"priority":"medium", "start": state.now-400.0, "endedAt":state.now-80.0,
            "memory":1.2, "machine":"win", "cores":2
        })
    };
    let response = report(json!({"jobs":[old("J100.1","1[mm]"),old("J100.2","2[mm]")]}));
    page.act(QueueIntent::Find { text: "J140".into() }, &state);
    assert!(page.answered(&query, &response));
    assert!(!page.list(&state).rows.iter().any(|r| r.id == "J100"));
    page.act(QueueIntent::Find { text: "J100".into() }, &state);
    page.act(QueueIntent::AllEnded, &state);
    assert!(page.answered(&query, &response));
    let row = page.list(&state).rows.pop().unwrap();
    assert_eq!(row.id, "J100");
    assert_eq!(row.params[0].value, "1, 2 mm");
    assert_eq!(row.controls.buttons[0].command, QueueCommand::Again);
    let open = page.act(QueueIntent::Open { id: "J100.2".into() }, &state);
    assert!(matches!(action(open, false), Action::Show { jobs, .. } if jobs == ["J100.2"]));
    assert!(page.list(&state).rows[0].detail.as_ref().unwrap().runs.as_ref().unwrap().tiles[1].picked);
    let again = page.act(command("J100", QueueCommand::Again), &state);
    assert!(matches!(action(again, false), Action::Again { jobs, .. } if jobs == ["J100.1", "J100.2"]));
}

#[test]
fn history_pages_skip_live_duplicates_and_keep_the_original_folder_of_a_run() {
    let state = Example::load().state;
    let mut page = Memory::default();
    let history = request(page.act(QueueIntent::AllEnded, &state));
    let jobs = (79..=140)
        .rev()
        .map(|n| {
            json!({
                "id": format!("J{n}"), "state":"done","name":"Ring","file":"Ring.java",
                "project":"fan-noise","agent":"Codex","params":{},"priority":"high","endedAt": state.now-400.0
            })
        })
        .collect::<Vec<_>>();
    page.answered(&history, &report(json!({"jobs":jobs})));
    let view = page.list(&state);
    assert_eq!(view.rows.iter().filter(|row| row.id == "J140").count(), 1);
    assert!(view.rows.iter().any(|row| row.id == "J79"));
    assert!(view.more.is_empty());
    let files = page.act(QueueIntent::Files { job: "J142.14".into() }, &state);
    assert_eq!(files, Next::Show(PageName::Files, "J142".into()));
}
