use super::*;
use crate::shared::example;
use comsolq_shared::{Answer, settings::Change, work::Context};

const OWNER: history::By = history::By { who: "owner", command: None };

fn request(action: Machine) -> Request {
    Request { context: Context::owner(), action: Action::Machine(action) }
}

fn add() -> Machine {
    Machine::Add {
        name: "Lab PC".into(),
        address: "lab".into(),
        limits: Change { core_limit: Some(8), ..Change::default() },
    }
}

fn edit(id: &str, name: &str, address: Option<&str>) -> Machine {
    Machine::Edit {
        machine: id.into(),
        name: Some(name.into()),
        address: address.map(str::to_owned),
        folder: None,
        comsol: None,
        limits: Change::default(),
    }
}

fn sample(host: &str) -> Result<probe::Description> {
    assert!(matches!(host, "lab" | "second"));
    Ok(probe::Description {
        system: "macOS 27".into(),
        core_groups: Vec::new(),
        chip: "CPU".into(),
        cores: if host == "lab" { 12 } else { 6 },
        memory_mb: 32768,
        gpu: None,
        comsol: "/Applications/COMSOL64/Multiphysics".into(),
        version: "6.4".into(),
        folder: "/jobs".into(),
    })
}

fn run(db: &mut Connection, action: Machine) -> Result<Report> {
    let request = request(action);
    let prepared = prepare_with(resolve(db, &request)?, sample)?;
    commit(db, OWNER, &request, prepared)
}

fn restore(db: &mut Connection, event: &Report) -> Result<()> {
    let result = history::undo(db, OWNER, event.undo.unwrap(), &Context::owner(), |tx, kind, before| {
        assert_eq!(kind, KIND);
        super::super::undo(tx, before)
    })?;
    assert!(matches!(result, Answer::Done { .. }));
    Ok(())
}

#[test]
fn add_check_edit_and_undo_are_one_change_each() -> Result<()> {
    let mut db = example::database();
    let added = run(&mut db, add())?;
    assert_eq!(added.data["id"], "lab-pc");
    assert_eq!(crate::settings::machine_codes(&db)?["lab-pc"], "M");
    assert_eq!(added.data["machine"]["coreLimit"], 8);
    assert_eq!(added.data["machine"]["memoryLimit"], 25);
    assert_eq!(added.data["machine"]["online"], false);
    let checked = run(&mut db, Machine::Check { machine: "lab".into() })?;
    assert!(checked.message.contains("6.4") && checked.undo.is_none());
    let edited = run(&mut db, edit("Lab PC", "New name", Some("second")))?;
    assert_eq!(edited.data["id"], "lab-pc");
    assert_eq!(edited.data["machine"]["coreLimit"], 6);
    assert_eq!(edited.data["machine"]["name"], "New name");
    restore(&mut db, &edited)?;
    let saved = Record::get(&db, "lab-pc")?.unwrap();
    assert_eq!(saved.name, "Lab PC");
    assert_eq!(saved.core_limit, 8);
    assert_eq!(saved.address.as_deref(), Some("lab"));
    restore(&mut db, &added)?;
    assert!(Record::get(&db, "lab-pc")?.unwrap().removed_at.is_some());
    assert!(!crate::settings::machine_codes(&db)?.contains_key("lab-pc"));
    run(&mut db, add())?;
    Ok(())
}

#[test]
fn only_past_jobs_can_stay_on_a_removed_machine() -> Result<()> {
    let mut db = example::database();
    let event = run(&mut db, add())?;
    let remove = Machine::Remove { machine: "lab".into() };
    db.execute("UPDATE attempt SET machine_id='lab-pc' WHERE id IN (1,3)", [])?;
    assert!(run(&mut db, remove.clone()).is_err());
    assert!(restore(&mut db, &event).is_err());
    db.execute("UPDATE attempt SET machine_id='win' WHERE id=3", [])?;
    let req = request(remove.clone());
    let prepared = prepare_with(resolve(&db, &req)?, sample)?;
    db.execute("UPDATE job SET asked_machine='lab-pc' WHERE id='J2.3'", [])?;
    assert!(commit(&mut db, OWNER, &req, prepared).is_err());
    assert!(run(&mut db, edit("lab", "Lab", Some("second"))).is_err());
    db.execute("UPDATE job SET asked_machine=NULL WHERE id='J2.3'", [])?;
    let removed = run(&mut db, remove)?;
    assert!(Record::get(&db, "lab-pc")?.unwrap().removed_at.is_some());
    let past: String = db.query_row("SELECT machine_id FROM attempt WHERE id=1", [], |row| row.get(0))?;
    assert_eq!(past, "lab-pc");
    restore(&mut db, &removed)?;
    assert!(Record::get(&db, "lab-pc")?.unwrap().removed_at.is_none());
    Ok(())
}

#[test]
fn invalid_combinations_and_stale_checks_leave_the_database_alone() -> Result<()> {
    let mut db = example::database();
    for action in [
        Machine::Remove { machine: "win".into() },
        edit("win", "Home", Some("lab")),
        edit("win", "auto", None),
        Machine::Add { name: "Win".into(), address: "lab".into(), limits: Change::default() },
        Machine::Add { name: "Lab".into(), address: "-t".into(), limits: Change::default() },
    ] {
        assert!(resolve(&db, &request(action)).is_err());
    }
    let mut invalid = add();
    if let Machine::Add { limits, .. } = &mut invalid {
        limits.gpu_allowed = Some(true);
    }
    assert!(run(&mut db, invalid).is_err());
    assert!(Record::get(&db, "lab-pc")?.is_none());
    let req = request(add());
    assert!(prepare_with(resolve(&db, &req)?, |_| Err("offline".into())).is_err());
    let pending = prepare_with(resolve(&db, &req)?, sample)?;
    run(&mut db, add())?;
    assert!(commit(&mut db, OWNER, &req, pending).is_err());
    assert!(run(&mut db, edit("lab", "Windows", None)).is_err());
    let another = Machine::Add { name: "Other".into(), address: "LAB".into(), limits: Change::default() };
    assert!(resolve(&db, &request(another)).is_err());
    let req = request(Machine::Check { machine: "lab-pc".into() });
    let pending = prepare_with(resolve(&db, &req)?, sample)?;
    run(&mut db, edit("lab", "Changed", None))?;
    assert!(commit(&mut db, OWNER, &req, pending).is_err());
    assert_eq!(Record::get(&db, "lab-pc")?.unwrap().name, "Changed");
    Ok(())
}

#[test]
fn only_a_first_local_owner_add_can_install_a_helper() -> Result<()> {
    let mut db = example::database();
    let mut req = request(add());
    let source = resolve(&db, &req)?;
    assert!(first_add(&source, true));
    assert!(!first_add(&source, false));
    req.context.session = Some("codex:test".into());
    assert!(!first_add(&resolve(&db, &req)?, true));
    req.context.session = None;
    req.context.dry_run = true;
    assert!(!first_add(&resolve(&db, &req)?, true));
    run(&mut db, add())?;
    for action in [Machine::Check { machine: "lab".into() }, edit("lab", "New", Some("second"))] {
        assert!(!first_add(&resolve(&db, &request(action))?, true));
    }
    run(&mut db, Machine::Remove { machine: "lab".into() })?;
    assert!(!first_add(&resolve(&db, &request(add()))?, true));
    Ok(())
}

#[test]
fn preview_does_not_connect_write_or_add_history() -> Result<()> {
    let mut db = example::database();
    for action in [add(), edit("win", "Home", None)] {
        let mut req = request(action);
        req.context.dry_run = true;
        let prepared = prepare_with(resolve(&db, &req)?, |_| panic!("unexpected connection"))?;
        let result = commit(&mut db, OWNER, &req, prepared)?;
        assert!(result.undo.is_none() && result.data["dryRun"] == true);
    }
    assert!(Record::get(&db, "lab-pc")?.is_none());
    assert_eq!(Record::get(&db, "win")?.unwrap().name, "Windows");
    assert_eq!(db.query_row("SELECT count(*) FROM event", [], |row| row.get::<_, i64>(0))?, 0);
    run(&mut db, add())?;
    let was = Record::get(&db, "lab-pc")?;
    for action in [
        Machine::Check { machine: "lab".into() },
        edit("lab", "Changed", Some("second")),
        Machine::Remove { machine: "lab".into() },
    ] {
        let mut req = request(action);
        req.context.dry_run = true;
        let prepared = prepare_with(resolve(&db, &req)?, |_| panic!("unexpected connection"))?;
        assert!(commit(&mut db, OWNER, &req, prepared)?.undo.is_none());
        assert_eq!(Record::get(&db, "lab-pc")?, was);
    }
    Ok(())
}

#[test]
fn a_check_does_not_claim_a_missing_installation_or_replace_custom_folders() -> Result<()> {
    let mut db = example::database();
    run(&mut db, add())?;
    let req = request(Machine::Check { machine: "lab".into() });
    let pending = prepare_with(resolve(&db, &req)?, |host| {
        Ok(probe::Description { comsol: String::new(), version: String::new(), ..sample(host)? })
    })?;
    let report = commit(&mut db, OWNER, &req, pending)?;
    assert!(report.message.contains("not found"));
    let change = Machine::Edit {
        machine: "lab".into(),
        name: None,
        address: None,
        comsol: Some("/custom".into()),
        folder: Some("/new jobs".into()),
        limits: Change::default(),
    };
    run(&mut db, change)?;
    let checked = run(&mut db, Machine::Check { machine: "lab".into() })?;
    assert!(checked.message.contains("unverified"));
    let saved = Record::get(&db, "lab-pc")?.unwrap();
    assert_eq!(saved.info.comsol, "/custom");
    assert_eq!(saved.info.folder, "/new jobs");
    Ok(())
}
