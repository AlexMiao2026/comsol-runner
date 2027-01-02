use super::*;
use crate::{
    operations,
    shared::{example, history},
    submission,
};
use comsolq_engine::runs::command::required_replay_home;
use comsolq_shared::{
    State,
    connection::{Connection as Socket, Listener},
    files::Kind,
    settings,
    work::{self, Submit, Tell},
};
use rusqlite::Connection;
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

const AUTHOR: history::By = history::By { who: "test", command: None };

fn execute(db: &mut Connection, machine: &settings::Machine, call: Call, intake: Intake) -> Result<Answer> {
    let Request::Work(request) = call.request else { return Err("Expected work.".into()) };
    let state = State { machines: vec![machine.clone()], ..Default::default() };
    let report = match &request.action {
        Action::Submit(_) | Action::Again { .. } => {
            let source = submission::resolve_from(db, &request, intake)?;
            let prepared = submission::prepare(source, machine)?;
            submission::commit(db, AUTHOR, &request, prepared, &state, &Default::default())?
        }
        Action::Measure(Measure::File { .. }) => {
            let checked = submission::measure::Probe::check_from(&request, machine, &intake)?;
            checked.cached(db, true)?.unwrap()
        }
        Action::Fetch { .. } | Action::Clean { .. } => {
            let source = files::resolve_from(db, &request, intake.origin.as_ref())?;
            files::commit(db, AUTHOR, &request, files::prepare(source)?)?
        }
        _ => operations::act(
            db,
            AUTHOR,
            &request,
            &state,
            &Default::default(),
            &mut Default::default(),
            &Default::default(),
        )?,
    };
    Ok(Answer::Report(Box::new(report)))
}

struct Pair {
    db: Arc<Mutex<Connection>>,
    peer: Peer,
    _other: Peer,
    transfers: Transfers,
    lose: Arc<AtomicBool>,
}

impl Pair {
    fn new(jobs: &Path) -> Result<Self> {
        let db = example::database();
        db.execute(
            "INSERT INTO machine (id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,core_limit,memory_limit_mb)
             VALUES('lab','Lab','lab','','/jobs','macOS','CPU',8,8192,8,8192)",
            [],
        )?;
        let db = Arc::new(Mutex::new(db));
        let temp = tempfile::tempdir()?;
        let listener = Listener::bind(temp.path())?;
        let queue = db.clone();
        let machine = submission::tests::local(jobs);
        let remote = thread::spawn(move || {
            Peer::accept(listener.accept().unwrap(), true, move |peer, m, b| {
                receive(peer, "lab", m, b, |call, intake| {
                    execute(&mut queue.lock().unwrap(), &machine, call, intake).map_err(|e| e.to_string())
                })
            })
            .unwrap()
        });
        let transfers = Transfers::default();
        let server = transfers.clone();
        let lose = Arc::new(AtomicBool::new(false));
        let lost = lose.clone();
        let peer = Peer::accept_blocks(Socket::open(temp.path())?, true, move |_, m, b, block| {
            if m.starts_with("transfer.") {
                return server.handle(m, b, block);
            }
            let result = deliver(&server, m, b)?;
            if m == "gateway.publish" && lost.swap(false, Ordering::SeqCst) {
                return Err("Receipt lost.".into());
            }
            Ok(result)
        })?;
        Ok(Self { db, peer, _other: remote.join().unwrap(), transfers, lose })
    }

    fn run(&self, project: &Path, action: Action, dry_run: bool, any: bool) -> Result<Value> {
        let context =
            Context { project: project.display().to_string(), session: Some("codex:test".into()), dry_run, any };
        let mut call = Call { who: "test".into(), command: None, request: work::Request { action, context }.into() };
        let intake = capture(&mut call)?;
        let Answer::Report(report) = forward(&self.peer, &self.transfers, call, intake)? else {
            panic!("Expected a report")
        };
        Ok(report.data)
    }
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_queued_inputs_survive_edits_before_preparation_or_transfer() -> Result<()> {
    let home = required_replay_home()?;
    for helper in [false, true] {
        let temp = tempfile::tempdir_in(&home)?;
        let root = temp.path().canonicalize()?;
        let project = root.join("fan-noise");
        fs::create_dir(&project)?;
        let jobs = root.join("jobs");
        let file = project.join("TipSweep.java");
        let curve = root.join("curve.txt");
        let csv = project.join("cases.csv");
        let script = format!("//RUN in ../curve.txt\n{}", include_str!("../../../../docs/agents/TipSweep.java"));
        fs::write(&file, &script)?;
        fs::write(&curve, "original")?;
        fs::write(&csv, "length\n20\n40\n")?;
        let action = Action::Submit(Submit {
            experiment: None,
            python: None,
            request_id: None,
            files: vec![file.display().to_string()],
            runs: Some(csv.display().to_string()),
            name: None,
            project: None,
            params: vec![],
            each: vec![],
            study: None,
            tell: Tell::End,
            again: false,
            change: Default::default(),
        });
        let context = Context { project: project.display().to_string(), ..Context::owner() };
        let mut call = Call { who: "test".into(), command: None, request: work::Request { action, context }.into() };
        let intake = capture(&mut call)?;
        let saved = intake.snapshot.as_ref().unwrap().root();
        // Hold the request at the worker boundary. No timing assumptions about the compiler.
        fs::write(&file, "changed")?;
        fs::remove_file(&curve)?;
        fs::write(&csv, "length\n80\n")?;
        let pair = Pair::new(&jobs)?;
        let result = if helper {
            forward(&pair.peer, &pair.transfers, call, intake)?
        } else {
            execute(&mut pair.db.lock().unwrap(), &submission::tests::local(&jobs), call, intake)?
        };
        let Answer::Report(report) = result else { panic!("Expected a report") };
        assert_eq!(report.data["jobs"], json!(["J3.1", "J3.2"]));
        assert_eq!(fs::read_to_string(jobs.join("J3/original/TipSweep.java"))?, script);
        assert_eq!(fs::read_to_string(jobs.join("J3/original/curve.txt"))?, "original");
        let source: String = pair.db.lock().unwrap().query_row(
            "SELECT source FROM file WHERE submission_id=3 AND category='original' AND path='curve.txt'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(Path::new(&source), curve);
        assert!(!saved.exists());
    }
    Ok(())
}

fn clean(job: &str, kind: Kind) -> Action {
    Action::Clean {
        files: None,
        jobs: vec![job.into()],
        kinds: vec![kind],
        older_seconds: None,
        unfetched: false,
        preview: None,
    }
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_submit_from_helper_and_restore_only_matching_sources() -> Result<()> {
    let home = required_replay_home()?;
    let jobs = tempfile::tempdir_in(home)?;
    let pair = Pair::new(jobs.path())?;
    let temp = tempfile::tempdir()?;
    let project = temp.path().canonicalize()?.join("fan-noise");
    fs::create_dir(&project)?;
    let file = project.join("TipSweep.java");
    let script =
        format!("//RUN in ../curve.txt Helper.java\n{}", include_str!("../../../../docs/agents/TipSweep.java"));
    fs::write(&file, &script)?;
    fs::write(project.join("Helper.java"), "class Helper {}")?;
    let curve = temp.path().join("curve.txt");
    fs::write(&curve, "curve")?;
    let csv = project.join("cases.csv");
    fs::write(&csv, "length\n20\n40\n")?;
    let submit = Action::Submit(Submit {
        experiment: None,
        python: None,
        request_id: None,
        files: vec![file.display().to_string()],
        runs: Some(csv.display().to_string()),
        name: None,
        project: Some("test others".into()),
        params: vec![],
        each: vec![],
        study: None,
        tell: Tell::End,
        again: false,
        change: Default::default(),
    });
    assert_eq!(pair.run(&project, submit.clone(), true, false)?["jobs"], json!(["J3.1", "J3.2"]));
    assert!(!jobs.path().join("J3").exists());
    let measured = Action::Measure(Measure::File { file: file.display().to_string(), params: vec![], study: None });
    assert_eq!(pair.run(&project, measured, true, false)?["measurement"], "preview");
    assert_eq!(pair.run(&project, submit.clone(), false, false)?["project"], "test others");
    assert_eq!(pair.run(&project, submit.clone(), false, false)?["duplicates"], json!(["J3.1", "J3.2"]));
    let Action::Submit(mut other_project) = submit else { unreachable!() };
    other_project.project = Some("test Sonic".into());
    let preview = pair.run(&project, Action::Submit(other_project), true, false)?;
    assert_eq!(preview["project"], "test Sonic");
    assert_eq!(preview["jobs"], json!(["J4.1", "J4.2"]));
    assert_eq!(fs::read_to_string(jobs.path().join("J3/original/curve.txt"))?, "curve");
    assert_eq!(pair.run(&project, Action::Mine, false, false)?["ids"], json!(["J3"]));
    let other = temp.path().join("elsewhere/fan-noise");
    fs::create_dir_all(&other)?;
    assert_eq!(pair.run(&other, Action::Mine, false, false)?["ids"], json!([]));
    {
        let db = pair.db.lock().unwrap();
        let row: (String, String, String) = db.query_row(
            "SELECT s.machine_id,s.session,x.root FROM submission s
             JOIN submission_source x ON x.submission_id=s.id WHERE s.id=3",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(row, ("lab".into(), "codex:test@helper:lab".into(), format!("helper:lab:{}", project.display())));
        db.execute("UPDATE job SET state='stopped',ended_at=99000 WHERE submission_id=3", [])?;
        let request = work::Request {
            context: Context::owner(),
            action: Action::Again { jobs: vec!["J3.1".into()], change: Default::default() },
        };
        submission::prepare(submission::resolve(&db, &request)?, &submission::tests::local(jobs.path()))?;
    }
    let history = |root: &Path| Action::History {
        before: None,
        project: Some(root.canonicalize().unwrap().display().to_string()),
        last_seconds: None,
        state: None,
        search: None,
    };
    assert_eq!(pair.run(&project, history(&project), false, false)?["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(pair.run(&other, history(&other), false, false)?["jobs"], json!([]));
    pair.run(&project, clean("J3", Kind::Original), false, false)?;
    let again = Action::Again { jobs: vec!["J3.1".into()], change: Default::default() };
    assert!(pair.run(&other, again.clone(), false, true).is_err());
    fs::write(&curve, "changed")?;
    assert!(pair.run(&project, again.clone(), false, false).unwrap_err().to_string().contains("changed"));
    fs::write(&curve, "curve")?;
    let alias = temp.path().join("link");
    fs::hard_link(&curve, &alias)?;
    assert!(pair.run(&project, again.clone(), false, false).is_err());
    fs::remove_file(alias)?;
    let rerun = pair.run(&project, again, false, false)?;
    assert_eq!(rerun["id"], "J4");
    assert_eq!(rerun["project"], "test others");
    assert_eq!(fs::read_to_string(jobs.path().join("J4/original/curve.txt"))?, "curve");
    Ok(())
}

#[test]
#[ignore = "needs the replay program; run by host regression"]
fn replay_fetch_protects_results_until_receiver_acknowledges() -> Result<()> {
    let home = required_replay_home()?;
    let jobs = tempfile::tempdir_in(&home)?;
    let pair = Pair::new(jobs.path())?;
    let temp = tempfile::tempdir()?;
    let project = temp.path().canonicalize()?;
    let out = project.join("out");
    let folder = jobs.path().join("J2");
    let output = folder.join("results/J2.1/force.csv");
    fs::create_dir_all(output.parent().unwrap())?;
    fs::write(&output, "abc")?;
    {
        let db = pair.db.lock().unwrap();
        db.execute("UPDATE submission SET folder=? WHERE id=2", [folder.to_str()])?;
        db.execute("INSERT INTO submission_source VALUES(2,?)", [project.to_str()])?;
        db.execute(
            "UPDATE file SET bytes=3,sha256=? WHERE job_id='J2.1'",
            [format!("{:x}", sha2::Sha256::digest(b"abc"))],
        )?;
    }
    let fetched = || {
        pair.db
            .lock()
            .unwrap()
            .query_row("SELECT fetched_at IS NOT NULL FROM file WHERE job_id='J2.1'", [], |r| r.get::<_, bool>(0))
            .unwrap()
    };
    let fetch = |path: &Path, replace| Action::Fetch {
        jobs: vec!["J2.1".into()],
        kinds: vec![Kind::Results],
        to: path.display().to_string(),
        replace,
    };
    assert!(pair.run(&project, fetch(&out, false), false, false).is_err());
    assert!(pair.run(&project, fetch(&home, false), false, true).is_err());
    pair.run(&project, fetch(&out, false), true, true)?;
    assert!(!out.exists() && !fetched());
    pair.lose.store(true, Ordering::SeqCst);
    assert!(pair.run(&project, fetch(&out, false), false, true).unwrap_err().to_string().contains("Receipt lost"));
    let local = out.join("J2.1/force.csv");
    assert_eq!(fs::read_to_string(&local)?, "abc");
    assert!(!fetched());
    fs::write(&local, "mine")?;
    assert!(pair.run(&project, fetch(&out, false), false, true).is_err());
    assert_eq!(fs::read_to_string(&local)?, "mine");
    assert!(!fetched());
    pair.run(&project, fetch(&out, true), false, true)?;
    pair.run(&project, fetch(&out, false), false, true)?;
    assert!(fetched());
    assert_eq!(fs::read_to_string(&local)?, "abc");
    assert_eq!(fs::read_to_string(out.join("runs.csv"))?.lines().count(), 2);
    Ok(())
}

#[test]
#[ignore = "needs a private replay home; run by host regression"]
fn replay_python_helper_transfers_the_captured_header_and_cli_inputs() -> Result<()> {
    let temp = tempfile::tempdir_in(required_replay_home()?)?;
    let root = temp.path().canonicalize()?;
    let project = root.join("fan-noise");
    fs::create_dir(&project)?;
    let script = project.join("fan.py");
    let data = project.join("sample.txt");
    let module = project.join("helper.py");
    fs::write(&script, "#RUN in helper.py\n#RUN out result.json\nimport helper\n")?;
    fs::write(&data, "captured")?;
    fs::write(&module, "value = 1")?;
    let mut submit = submission::tests::submit(&script);
    submit.python =
        Some(Box::new(comsolq_shared::python::PythonJob { inputs: vec!["sample.txt".into()], ..Default::default() }));
    let context = Context { project: project.display().to_string(), ..Context::owner() };
    let request = work::Request { action: Action::Submit(submit), context };
    let mut call = Call { who: "test".into(), command: None, request: request.into() };
    let intake = capture(&mut call)?;
    fs::write(&script, "#RUN in other.txt")?;
    fs::write(&data, "changed")?;
    fs::remove_file(&module)?;
    let jobs = root.join("jobs");
    let pair = Pair::new(&jobs)?;
    let Answer::Report(report) = forward(&pair.peer, &pair.transfers, call, intake)? else {
        panic!("Expected a report")
    };
    assert_eq!(report.data["id"], "J3");
    assert_eq!(fs::read_to_string(jobs.join("J3/original/sample.txt"))?, "captured");
    assert_eq!(fs::read_to_string(jobs.join("J3/original/helper.py"))?, "value = 1");
    Ok(())
}
