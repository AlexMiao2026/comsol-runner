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

// Keep the full Cargo test names stable for existing exact filters.
include!("work_tests/cleaning.rs");
include!("work_tests/collection.rs");
include!("work_tests/undo.rs");
include!("work_tests/links.rs");
