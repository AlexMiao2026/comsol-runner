use super::{KIND, Restored, commit, expire, prepare, resolve, undo};
use crate::shared::{Result, example, history, now};
use comsolq_shared::files::Kind;
use comsolq_shared::work::{Action, Context, Report, Request};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

const BY: history::By = history::By { who: "owner", command: None };

struct Case {
    db: Connection,
    ctx: Context,
    root: PathBuf,
    _temp: tempfile::TempDir,
}

impl Case {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let db = example::database();
        let project = root.join("fan-noise");
        fs::create_dir(&project).unwrap();
        let jobs = root.join("jobs");
        db.execute("UPDATE machine SET job_folder=?", [jobs.to_str()]).unwrap();
        db.execute("DELETE FROM file", []).unwrap();
        for id in 1..=2 {
            db.execute("UPDATE submission SET folder=? WHERE id=?", params![jobs.join(format!("J{id}")).to_str(), id])
                .unwrap();
            db.execute("INSERT INTO submission_source VALUES (?,?)", params![id, project.to_str()]).unwrap();
        }
        let ctx = Context { project: project.display().to_string(), session: None, any: false, dry_run: false };
        let case = Case { db, ctx, root, _temp: temp };
        case.add(1, "J1", "a.csv");
        case.add(1, "J1", "b.csv");
        case.add(2, "J2.1", "J2.1/force.csv");
        case.add(2, "J2.2", "J2.2/force.csv");
        case
    }

    fn add(&self, number: i64, id: &str, name: &str) {
        let path = self.root.join(format!("jobs/J{number}/results")).join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, id).unwrap();
        self.db.execute(
            "INSERT INTO file (submission_id,category,path,job_id,state,bytes,sha256) VALUES (?,'results',?,?,'ready',?,?)",
            params![number,name,id,id.len() as i64,format!("{:x}",Sha256::digest(id))]).unwrap();
    }

    fn fetch(&self, id: &str, replace: bool) -> Action {
        Action::Fetch {
            jobs: vec![id.into()],
            kinds: vec![Kind::Results],
            to: self.root.join("out").display().to_string(),
            replace,
        }
    }

    fn clean(&self, jobs: &[&str], unfetched: bool) -> Action {
        Action::Clean {
            files: None,
            jobs: jobs.iter().map(|s| s.to_string()).collect(),
            kinds: vec![Kind::Results],
            older_seconds: None,
            unfetched,
            preview: None,
        }
    }

    fn run(&mut self, action: Action) -> Result<Report> {
        let request = Request { action, context: self.ctx.clone() };
        let prepared = prepare(resolve(&self.db, &request)?)?;
        commit(&mut self.db, BY, &request, prepared)
    }

    fn confirmed(&mut self, mut action: Action) -> Action {
        self.ctx.dry_run = true;
        let report = self.run(action.clone()).unwrap();
        let token = report.data["preview"].as_str().unwrap();
        assert!(report.message.contains(&format!("--preview {token}")));
        assert_eq!(self.run(action.clone()).unwrap().data["preview"], token);
        self.ctx.dry_run = false;
        let Action::Clean { preview, .. } = &mut action else { panic!() };
        *preview = Some(token.into());
        action
    }

    fn restore(&mut self, event: i64) -> Result<()> {
        let mut changes = Restored::default();
        let answer = history::undo(&mut self.db, BY, event, &self.ctx, |tx, kind, before| {
            assert_eq!(kind, KIND);
            undo(tx, before, &mut changes, self.ctx.dry_run)
        })?;
        if let comsolq_shared::Answer::Refused { message } = answer {
            return Err(message.into());
        }
        changes.commit();
        Ok(())
    }

    fn count(&self, sql: &str) -> i64 {
        self.db.query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

#[test]
fn clean_requires_the_verified_contents_of_even_an_unhashed_log() {
    let mut c = Case::new();
    let logs = c.root.join("jobs/J1/logs");
    fs::create_dir(&logs).unwrap();
    let file = logs.join("run.log");
    fs::write(&file, "first").unwrap();
    c.db.execute(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes)
                  VALUES(1,'logs','run.log','J1','ready',5)",
        [],
    )
    .unwrap();
    let mut clean = c.clean(&["J1"], true);
    let Action::Clean { kinds, .. } = &mut clean else { panic!() };
    kinds.push(Kind::Logs);
    let checked = c.confirmed(clean.clone());
    let modified = file.metadata().unwrap().modified().unwrap();
    fs::write(&file, "other").unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert_eq!(file.metadata().unwrap().modified().unwrap(), modified);
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    let checked = c.confirmed(clean.clone());
    fs::rename(&file, logs.join("previous.log")).unwrap();
    fs::write(&file, "other").unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='ready'"), 5);
    assert!(c.root.join("jobs/J1/results/a.csv").exists());
    let checked = c.confirmed(clean);
    let done = c.run(checked).unwrap();
    assert!(!file.exists());
    c.restore(done.undo.unwrap()).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "other");
}

#[test]
fn a_clean_preview_cannot_expand_its_scope_or_bypass_ownership() {
    let mut c = Case::new();
    let checked = c.confirmed(c.clean(&["J1"], true));
    let mut changed = checked.clone();
    let Action::Clean { kinds, .. } = &mut changed else { panic!() };
    kinds.push(Kind::Other);
    assert!(c.run(changed).unwrap_err().to_string().contains("Preview again"));
    let project = c.ctx.project.clone();
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    assert!(c.run(checked.clone()).unwrap_err().to_string().contains("--any"));
    c.ctx.project = project;
    c.add(1, "J1", "new.csv");
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    let checked = c.confirmed(c.clean(&["J1"], true));
    c.db.execute("UPDATE file SET fetched_at=1 WHERE path='b.csv'", []).unwrap();
    assert!(c.run(checked).unwrap_err().to_string().contains("Preview again"));
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    assert_eq!(fs::read_dir(c.root.join("jobs/J1/results")).unwrap().count(), 3);
}

#[test]
fn partial_collection_changes_the_folder_even_when_other_results_are_unfetched() {
    let mut c = Case::new();
    let batch = |c: &Case| super::read(&c.db).unwrap().into_iter().find(|f| f.id == "J2").unwrap();
    let before = batch(&c);
    assert_eq!(before.unfetched_count, 2);
    c.run(c.fetch("J2.1", false)).unwrap();
    let after = batch(&c);
    assert_eq!(after.unfetched_count, 1);
    assert!(before.unfetched && after.unfetched);
    assert_eq!((before.sizes, before.files), (after.sizes, after.files));
    assert_ne!(before, after);
}

#[test]
fn fetching_checks_all_conflicts_and_marks_only_verified_copies() {
    let mut c = Case::new();
    c.ctx.dry_run = true;
    c.run(c.fetch("J1", false)).unwrap();
    let out = c.root.join("out");
    assert!(!out.exists());
    c.ctx.dry_run = false;
    fs::create_dir(&out).unwrap();
    fs::write(out.join("b.csv"), "old").unwrap();
    assert!(c.run(c.fetch("J1", false)).unwrap_err().to_string().contains("b.csv"));
    assert!(!out.join("a.csv").exists());
    assert_eq!(c.count("SELECT count(*) FROM event"), 0);
    c.run(c.fetch("J1", true)).unwrap();
    c.run(c.fetch("J1", false)).unwrap();
    assert_eq!(fs::read_to_string(out.join("b.csv")).unwrap(), "J1");
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 2);
    let action = c.clean(&["J1", "J2"], false);
    c.ctx.dry_run = true;
    let preview = c.run(action.clone()).unwrap();
    assert_eq!(preview.data["bytes"], 4);
    assert!(preview.message.contains("unfinished"));
    c.ctx.dry_run = false;
    let result = c.run(action).unwrap();
    assert_eq!(preview.data["files"], result.data["files"]);
    assert!(out.join("a.csv").exists());
    assert!(!c.root.join("jobs/J1/results/a.csv").exists());
    assert!(c.root.join("jobs/J2/results/J2.1/force.csv").exists());
    c.restore(result.undo.unwrap()).unwrap();
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='ready'"), 4);
}

#[test]
fn the_batch_table_merges_and_only_named_unfinished_runs_are_copied() {
    let mut c = Case::new();
    assert_eq!(c.run(c.fetch("J2", false)).unwrap().code, 4);
    let out = c.root.join("out");
    assert!(out.join("J2.1/force.csv").exists());
    assert!(!out.join("J2.2").exists());
    c.db.execute("UPDATE job SET state='failed', error_title='Stopped early', ended_at=80000 WHERE id='J2.2'", [])
        .unwrap();
    assert_eq!(c.run(c.fetch("J2", false)).unwrap().code, 1);
    assert!(!out.join("J2.2").exists());
    let report = c.run(c.fetch("J2.2", false)).unwrap();
    assert!(report.message.contains("unfinished"));
    assert!(out.join("J2.2/force.csv").exists());
    let rows =
        csv::Reader::from_path(out.join("runs.csv")).unwrap().records().collect::<csv::Result<Vec<_>>>().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().any(|row| &row[0] == "J2.2" && &row[2] == "failed"));
    fs::write(out.join("runs.csv"), "unrelated data").unwrap();
    assert!(c.run(c.fetch("J2.1", true)).is_err());
    assert_eq!(fs::read_to_string(out.join("runs.csv")).unwrap(), "unrelated data");
}

fn with_replacement() -> Case {
    let c = Case::new();
    let folder = c.root.join("jobs/J3");
    fs::create_dir_all(folder.join("model")).unwrap();
    fs::write(folder.join("model/partial.mph"), "partial").unwrap();
    c.db.execute(
        "INSERT INTO submission(id,name,project,agent,machine_id,folder,submitted_at)
         VALUES (3,'Clip','fan-noise','Codex','win',?,97000)",
        [folder.to_str()],
    )
    .unwrap();
    c.db.execute("INSERT INTO submission_source VALUES(3,?)", [&c.ctx.project]).unwrap();
    c.db.execute_batch(
        "UPDATE job SET latest=0,state='failed',ended_at=96000,error_title='Failed' WHERE id='J2.2';
         INSERT INTO job(id,submission_id,run,name,script,kind,gpu_able,params,setup,fingerprint,place,again_of,state,ended_at,error_title)
         VALUES ('J3',3,0,'Clip','Clip.java','load',1,'{}','s3','f3',5,'J2.2','failed',98000,'Failed again');",
    ).unwrap();
    c.db.execute(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes,sha256)
         VALUES(3,'model','partial.mph','J3','ready',7,?)",
        [format!("{:x}", Sha256::digest("partial"))],
    )
    .unwrap();
    c
}

#[test]
fn an_old_run_number_fetches_its_failed_replacements_model_but_a_batch_skips_it() {
    let mut c = with_replacement();
    let model = |job: &str| Action::Fetch {
        jobs: vec![job.into()],
        kinds: vec![Kind::Model],
        to: c.root.join("out").display().to_string(),
        replace: false,
    };
    let batch = model("J2");
    let run = model("J2.2");
    let result = c.run(batch).unwrap();
    assert_eq!(result.code, 1);
    assert!(result.message.contains("J3 failed, unfinished, left out"));
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 0);
    let result = c.run(run).unwrap();
    assert_eq!(result.code, 1);
    assert_eq!(fs::read_to_string(c.root.join("out/partial.mph")).unwrap(), "partial");
    assert_eq!(c.count("SELECT count(fetched_at) FROM file WHERE job_id='J3'"), 1);
}

#[test]
fn cleaning_a_batch_or_run_only_touches_its_own_folder_even_after_a_rerun() {
    let mut c = with_replacement();
    let old = c.root.join("jobs/J2/model/J2.2/partial.mph");
    let replacement = c.root.join("jobs/J3/model/partial.mph");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "old").unwrap();
    c.db.execute(
        "INSERT INTO file(submission_id,category,path,job_id,state,bytes,sha256)
         VALUES(2,'model','J2.2/partial.mph','J2.2','ready',3,?)",
        [format!("{:x}", Sha256::digest("old"))],
    )
    .unwrap();
    let clean = |id: &str| Action::Clean {
        files: None,
        jobs: vec![id.into()],
        kinds: vec![Kind::Model],
        older_seconds: None,
        unfetched: false,
        preview: None,
    };
    assert!(c.run(clean("J2")).unwrap().undo.is_none());
    c.db.execute("UPDATE job SET state='stopped',ended_at=99000 WHERE id='J2.3'", []).unwrap();
    let folders = super::read(&c.db).unwrap();
    let batch = folders.iter().find(|f| f.id == "J2").unwrap();
    assert_eq!((batch.runs, batch.open, batch.sizes.model), (3, false, 3.0 / super::MB));
    for id in ["J2", "J2.2"] {
        let checked = c.confirmed(clean(id));
        let report = c.run(checked).unwrap();
        assert_eq!(report.data["files"], serde_json::json!(["J2/model/J2.2/partial.mph"]));
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(&replacement).unwrap(), "partial");
        c.restore(report.undo.unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "old");
    }
}

#[test]
fn undo_checks_the_project_and_verifies_trash_without_moving_it_during_a_preview() {
    let mut c = Case::new();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    for dry_run in [false, true] {
        c.ctx.dry_run = dry_run;
        assert!(c.restore(event).unwrap_err().to_string().contains("--any"));
    }
    c.ctx.any = true;
    c.restore(event).unwrap();
    assert_eq!(c.count("SELECT count(*) FROM event"), 1);
    assert_eq!(c.count("SELECT count(*) FROM file WHERE state='deleted'"), 2);
    let original = c.root.join("jobs/J1/results/a.csv");
    assert!(!original.exists());
    fs::write(&original, "new").unwrap();
    assert!(c.restore(event).is_err());
    fs::remove_file(&original).unwrap();
    c.ctx.dry_run = false;
    c.restore(event).unwrap();
    assert_eq!(fs::read_to_string(original).unwrap(), "J1");
}

#[test]
fn project_age_unfetched_and_stale_selection_are_checked_before_cleaning() {
    let mut c = Case::new();
    assert!(c.run(c.clean(&["J1"], false)).unwrap().undo.is_none());
    let request = Request { context: c.ctx.clone(), action: c.clean(&["J1"], true) };
    let prepared = prepare(resolve(&c.db, &request).unwrap()).unwrap();
    c.run(c.fetch("J1", false)).unwrap();
    assert!(commit(&mut c.db, BY, &request, prepared).is_err());
    c.ctx.project = c.root.join("elsewhere/fan-noise").display().to_string();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    let mut older = c.clean(&[], true);
    if let Action::Clean { older_seconds, .. } = &mut older {
        *older_seconds = Some(60);
    }
    assert!(c.run(older.clone()).unwrap().undo.is_none());
    c.ctx.any = true;
    let event = c.run(older).unwrap().undo.unwrap();
    let a = c.root.join("jobs/J1/results/a.csv");
    let b = c.root.join("jobs/J1/results/b.csv");
    fs::write(&b, "new").unwrap();
    assert!(c.restore(event).is_err());
    assert!(!a.exists());
    assert_eq!(fs::read_to_string(&b).unwrap(), "new");
    fs::remove_file(b).unwrap();
    c.restore(event).unwrap();
    assert_eq!(fs::read_to_string(a).unwrap(), "J1");
}

#[test]
fn transaction_errors_roll_back_replacements_deletions_and_undo() {
    let mut c = Case::new();
    let out = c.root.join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("a.csv"), "old").unwrap();
    c.db.execute_batch(
        "CREATE TRIGGER reject BEFORE UPDATE ON file WHEN NEW.path='b.csv'
        BEGIN SELECT raise(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(c.run(c.fetch("J1", true)).is_err());
    assert_eq!(fs::read_to_string(out.join("a.csv")).unwrap(), "old");
    assert!(!out.join("b.csv").exists());
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    let a = c.root.join("jobs/J1/results/a.csv");
    assert!(a.exists());
    c.db.execute_batch("DROP TRIGGER reject").unwrap();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    c.db.execute_batch(
        "CREATE TRIGGER reject BEFORE UPDATE OF undone_at ON event
        BEGIN SELECT raise(ABORT,'test'); END;",
    )
    .unwrap();
    assert!(c.restore(event).is_err());
    assert!(!a.exists());
    c.db.execute_batch("DROP TRIGGER reject").unwrap();
    c.restore(event).unwrap();
    assert!(a.exists());
}

#[test]
fn expiry_removes_only_the_files_of_that_cleaning_and_is_retryable() {
    let mut c = Case::new();
    let event = c.run(c.clean(&["J1"], true)).unwrap().undo.unwrap();
    let trash = c.root.join("jobs/J1/.trash");
    let first = trash.join(format!("{event}-0"));
    let second = trash.join(format!("{event}-1"));
    fs::write(trash.join("extra"), "unrelated").unwrap();
    expire(&mut c.db).unwrap();
    assert!(first.exists());
    let past = now() - 600001;
    c.db.execute("UPDATE event SET time=?1,before=json_set(before,'$.at',?1) WHERE id=?2", params![past, event])
        .unwrap();
    c.db.execute("UPDATE file SET deleted_at=? WHERE state='deleted'", [past]).unwrap();
    assert!(c.restore(event).is_err());
    fs::rename(&second, trash.join("saved")).unwrap();
    fs::write(&second, "replacement").unwrap();
    assert!(expire(&mut c.db).is_err());
    assert!(first.exists());
    fs::remove_file(&second).unwrap();
    fs::rename(trash.join("saved"), &second).unwrap();
    expire(&mut c.db).unwrap();
    assert!(!first.exists() && !second.exists());
    assert!(trash.join("extra").exists());
    assert_eq!(c.count("SELECT count(before) FROM event"), 0);
}

fn link_dir(source: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, link).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(source)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[test]
fn swapping_the_destination_for_a_link_after_preparation_cannot_redirect_cleanup() {
    let mut c = Case::new();
    let out = c.root.join("out");
    let elsewhere = c.root.join("elsewhere");
    fs::create_dir(&out).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    let request = Request { context: c.ctx.clone(), action: c.fetch("J1", false) };
    let prepared = prepare(resolve(&c.db, &request).unwrap()).unwrap();
    for file in fs::read_dir(&out).unwrap() {
        fs::write(elsewhere.join(file.unwrap().file_name()), "keep").unwrap();
    }
    fs::rename(&out, c.root.join("moved")).unwrap();
    link_dir(&elsewhere, &out);
    assert!(commit(&mut c.db, BY, &request, prepared).is_err());
    assert_eq!(fs::read_dir(elsewhere).unwrap().count(), 2);
    assert_eq!(c.count("SELECT count(fetched_at) FROM file"), 0);
}

#[test]
fn links_tampering_and_unsafe_destinations_never_touch_the_target() {
    let mut c = Case::new();
    let jobs = c.root.join("jobs");
    let actual = c.root.join("actual");
    fs::rename(&jobs, &actual).unwrap();
    link_dir(&actual, &jobs);
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    assert!(c.run(c.fetch("J1", false)).is_err());
    #[cfg(windows)]
    fs::remove_dir(&jobs).unwrap();
    #[cfg(unix)]
    fs::remove_file(&jobs).unwrap();
    fs::rename(&actual, &jobs).unwrap();
    let mut action = c.fetch("J1", true);
    if let Action::Fetch { to, .. } = &mut action {
        *to = jobs.join("J1/logs").display().to_string();
    }
    assert!(c.run(action).is_err());
    link_dir(&jobs, &c.root.join("out"));
    assert!(c.run(c.fetch("J1", true)).is_err());
    let a = jobs.join("J1/results/a.csv");
    let other = c.root.join("outside");
    fs::hard_link(&a, &other).unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    fs::remove_file(&other).unwrap();
    fs::write(&a, "J2").unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    fs::write(&a, "J1").unwrap();
    c.db.execute("UPDATE file SET path='../results/a.csv' WHERE path='a.csv'", []).unwrap();
    assert!(c.run(c.clean(&["J1"], true)).is_err());
    assert!(a.exists());
}

#[test]
fn exact_clean_requires_a_preview_and_cannot_reach_a_sibling_or_a_different_run() {
    let mut c = Case::new();
    let exact = |paths: &[&str]| Action::Clean {
        jobs: vec![],
        kinds: vec![],
        older_seconds: None,
        unfetched: true,
        preview: None,
        files: Some(paths.iter().map(|p| p.to_string()).collect()),
    };
    let a = "J2/results/J2.1/force.csv";
    let b = "J2/results/J2.2/force.csv";
    assert!(c.run(exact(&[a])).is_err());
    c.ctx.dry_run = true;
    assert!(c.run(exact(&[a])).is_err());
    c.db.execute("UPDATE job SET state='stopped', ended_at=99000 WHERE ended_at IS NULL", []).unwrap();
    for paths in [&[][..], &[a, a], &["J2/results/../x"], &["J2/results/force.csv"]] {
        assert!(c.run(exact(paths)).is_err());
    }
    let mut broad = exact(&[a]);
    let Action::Clean { jobs, kinds, .. } = &mut broad else { panic!() };
    jobs.push("J2".into());
    kinds.push(Kind::Results);
    assert!(c.run(broad).is_err());
    let mut protected = exact(&[a]);
    let Action::Clean { unfetched, .. } = &mut protected else { panic!() };
    *unfetched = false;
    assert_eq!(c.run(protected).unwrap().data["files"], serde_json::json!([]));
    let confirmed = c.confirmed(exact(&[a]));
    let mut swapped = confirmed.clone();
    let Action::Clean { files, .. } = &mut swapped else { panic!() };
    *files = Some(vec![b.into()]);
    assert!(c.run(swapped).unwrap_err().to_string().contains("Preview again"));
    let report = c.run(confirmed).unwrap();
    assert_eq!(report.data["files"], serde_json::json!([a]));
    assert!(!c.root.join("jobs").join(a).exists());
    assert!(c.root.join("jobs").join(b).exists());
    c.restore(report.undo.unwrap()).unwrap();
    assert!(c.root.join("jobs").join(a).exists());
}

#[test]
fn listing_uses_real_timestamps_and_keeps_missing_paths_unknown() {
    let case = Case::new();
    let path = case.root.join("jobs/J1/results/a.csv");
    let info = fs::metadata(&path).unwrap();
    let stamp = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let listing = || {
        let answer = super::act(&case.db, comsolq_shared::files::Request::Details { folder: "J1".into() }).unwrap();
        let comsolq_shared::Answer::Folder { mut files, .. } = answer else { panic!() };
        files.remove(0)
    };
    let file = listing();
    assert_eq!(file.modified_at, Some(stamp(info.modified().unwrap())));
    assert_eq!(file.created_at, info.created().ok().map(stamp));
    fs::remove_file(path).unwrap();
    let missing = listing();
    assert_eq!((missing.created_at, missing.modified_at), (None, None));
}
