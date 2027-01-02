fn python_batch() -> Result<Connection> {
    let db = setup();
    let job = json!({"environment":"science", "requires":["numpy"], "inputs":["values.csv"], "outputs":["force.csv"]});
    db.execute(
        "UPDATE job SET script='force.py',kind='sweep',gpu_able=0,python=?,
         params=json_object('seed_id','trial['||run||']') WHERE submission_id=2",
        [job.to_string()],
    )?;
    db.execute("UPDATE job_input SET class='force.py' WHERE job_id LIKE 'J2.%'", [])?;
    Ok(db)
}

#[test]
fn python_keeps_parameters_and_environment_across_reports_and_timeline() -> Result<()> {
    let mut db = python_batch()?;
    db.execute("UPDATE attempt SET cpu_seconds=0.125,peak_memory_mb=28 WHERE job_id='J2.1'", [])?;
    let state = State { jobs: crate::queue::read(&db)?.jobs, ..State::default() };
    let member = state.jobs.iter().find(|j| j.id == "J2.1").unwrap();
    assert_eq!(member.keep_model, None);
    assert_eq!(member.own, [("seed_id".into(), "trial[1]".into())]);
    assert!(member.step.word.is_empty());
    let shown = reports::show(&db, &["J2.1".into()], None, false, &state, &Default::default())?;
    assert!(shown.message.contains("Python environment science"));
    assert!(shown.message.contains("0.125 CPU seconds"));
    assert!(shown.message.contains("28 MB peak RAM"));
    assert!(shown.data["jobs"][0]["editState"]["keepModel"].is_null());
    let history = reports::history(&db, &context(), None, None, None, Some("force.py"), None)?;
    for report in [shown, history] {
        let job = &report.data["jobs"][0];
        assert_eq!(job["id"], "J2.1");
        assert_eq!(job["runtime"], "python");
        assert_eq!(job["cpuSeconds"], 0.125);
        assert_eq!(job["peakMemory"], 28. / 1024.);
        assert_eq!(job["params"]["seed_id"], "trial[1]");
        assert_eq!(
            job["python"],
            json!({
                "environment":"science", "requires":["numpy"], "inputs":["values.csv"], "outputs":["force.csv"]
            })
        );
    }
    let timeline = crate::queue::timeline::page(&db, 0)?;
    assert!(timeline.runs.iter().find(|run| run.id == "J2.1").unwrap().python);
    let one = waiting(&mut db, &["J2.1"]);
    assert_eq!(one.code, 0);
    assert_eq!(one.data["jobs"][0]["runtime"], "python");
    assert_eq!(one.data["jobs"][0]["params"]["seed_id"], "trial[1]");
    assert_eq!(waiting(&mut db, &["J2"]).code, 4);
    Ok(())
}

#[test]
fn python_refuses_model_edits_and_stops_without_waiting_for_solved_steps() -> Result<()> {
    let mut db = python_batch()?;
    let change = Changes { keep_model: Some(true), ..Changes::default() };
    let guarded = guarded_set(&db, &["J2.3"], change.clone());
    for edit in [guarded, Action::Set { jobs: vec!["J2.3".into()], change }] {
        assert!(refused_edit(&mut db, edit).contains("Keep model applies only to COMSOL"));
    }
    assert_eq!(number(&db, "SELECT count(*) FROM event"), 0);
    let report = ask(
        &mut db,
        Action::Stop { jobs: vec!["J2".into()], mine: false, waiting_only: false, keep: true, note: None },
    );
    assert!(!report.message.contains("solved steps"));
    assert_eq!(number(&db, "SELECT force_stop FROM job_input WHERE job_id='J2.2'"), 1);
    assert_eq!(waiting(&mut db, &["J2.3"]).code, 3);
    back(&mut db, &report)?;
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='waiting' AND python IS NOT NULL"), 1);
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE state='stopping' AND python IS NOT NULL"), 1);
    Ok(())
}

#[test]
fn python_resource_edits_need_a_matching_environment_even_on_auto() -> Result<()> {
    use comsolq_engine::schedule::Inputs;
    use comsolq_shared::python::{PythonEnvironment, PythonJob};

    let mut db = python_batch()?;
    let mut inputs = Inputs::default();
    inputs.jobs.entry("J2.3".into()).or_default().python =
        Some(PythonJob { environment: "science".into(), requires: vec!["numpy".into()], ..Default::default() });
    let mut state = State::default();
    state
        .python_environments
        .insert("win".into(), vec![PythonEnvironment { name: "science".into(), ..Default::default() }]);
    let change = Changes { cores: Some(Choice::Fixed(8)), ..Default::default() };
    let request = Request { context: context(), action: Action::Set { jobs: vec!["J2.3".into()], change } };
    let error = act(&mut db, BY, &request, &state, &inputs, &mut Delivery::default(), &Default::default()).unwrap_err();
    assert!(error.to_string().contains("numpy"));
    assert_eq!(number(&db, "SELECT count(*) FROM job WHERE asked_cores IS NOT NULL"), 0);
    state.python_environments.get_mut("win").unwrap()[0].packages.insert("numpy".into(), "2".into());
    act(&mut db, BY, &request, &state, &inputs, &mut Delivery::default(), &Default::default())?;
    assert_eq!(number(&db, "SELECT asked_cores FROM job WHERE id='J2.3'"), 8);
    Ok(())
}

#[test]
fn python_wait_only_reports_trusted_diagnostics() -> Result<()> {
    let mut db = python_batch()?;
    let exit = "Python exited with code 7. See script.log.";
    finish(&mut db, "J2.2", Some(exit));
    assert_eq!(waiting(&mut db, &["J2.2"]).data["jobs"][0]["error"], exit);
    let failure = MemoryError::Refused { cap_mb: 4096 };
    db.execute("UPDATE job SET error_detail=? WHERE id='J2.3'", [failure.detail(None)?])?;
    finish(&mut db, "J2.3", Some("Out of memory. Untrusted script text."));
    let report = waiting(&mut db, &["J2"]);
    assert_eq!(report.code, 1);
    assert!(report.message.contains("Python ran out of memory"));
    assert!(report.message.contains("4 GB"));
    assert!(!report.message.contains("mesh"));
    assert!(!report.data.to_string().contains("Untrusted"));
    Ok(())
}
