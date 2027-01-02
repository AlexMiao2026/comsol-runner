//! Explicitly annotate an ended legacy job without following replacements or moving files.

use crate::{
    shared::{Result, history},
    submission,
};
use comsolq_shared::{
    experiment::ExperimentSpec,
    work::{Context, Report, valid_job_id},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::collections::BTreeMap;

fn signature(db: &Connection, job: &str) -> Result<String> {
    let (batch, script, study, params, mixed, python) = db.query_row(
        "SELECT submission_id,script,study,params,
            EXISTS(SELECT 1 FROM job k WHERE k.submission_id=j.submission_id AND k.script<>j.script), j.python
         FROM job j WHERE id=?",
        [job],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        },
    )?;
    // Older batches stored one shared set of hashes without per-script input membership.
    if mixed {
        return Err(format!("{job} belongs to a batch with different scripts. Its inputs cannot be identified.").into());
    }
    let mut query = db.prepare("SELECT path,sha256 FROM file WHERE submission_id=? AND category='original'")?;
    let originals = query
        .query_map([batch], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut files = BTreeMap::new();
    for (path, hash) in &originals {
        let hash =
            hash.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| format!("Missing input hash for {path}."))?;
        files.insert(path.as_str(), hash);
    }
    if !files.contains_key(script.as_str()) {
        return Err(format!("Missing the original input record for {job}.").into());
    }
    let saved: BTreeMap<String, String> = serde_json::from_str(&params)?;
    let values = saved.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let python = python.as_deref().map(serde_json::from_str).transpose()?;
    submission::input_signature(&script, study.as_deref(), &values, &files, python.as_ref())
}

pub fn link(db: &mut Connection, by: history::By, job: &str, number: &str, ctx: &Context) -> Result<Report> {
    if !valid_job_id(job) {
        return Err("Give one exact job ID, such as J142.4.".into());
    }
    let spec = ExperimentSpec::parse(number)?;
    let tx = db.transaction()?;
    let (owned, ended, linked, project) = tx
        .query_row(
            "SELECT x.root IS ?1, j.ended_at IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM attempt WHERE job_id=j.id AND ended_at IS NULL), j.experiment_id IS NOT NULL, s.project
             FROM job j JOIN submission s ON s.id=j.submission_id
             LEFT JOIN submission_source x ON x.submission_id=j.submission_id WHERE j.id=?2",
            params![ctx.project, job],
            |row| {
                Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?, row.get::<_, bool>(2)?, row.get::<_, String>(3)?))
            },
        )
        .optional()?
        .ok_or_else(|| format!("No individual job {job}. Give one job ID, including its batch member number."))?;
    if !ctx.any && !owned {
        return Err(format!("{job} belongs to another project.").into());
    }
    if !ended {
        return Err(format!("Wait for {job} to finish before linking it.").into());
    }
    // Several named projects can share a root. Even --any must not change a job's project.
    let registered = tx
        .query_row("SELECT name FROM project_registry WHERE code=?", [&spec.code], |row| row.get::<_, String>(0))
        .optional()?
        .ok_or_else(|| format!("Register project {} before linking a job.", spec.code))?;
    if !registered.eq_ignore_ascii_case(&project) {
        return Err(format!("{job} belongs to {project}, but {} is registered to {registered}.", spec.code).into());
    }
    if !linked {
        let id = super::resolve(&tx, &spec, &signature(&tx, job)?)?;
        tx.execute("UPDATE job SET experiment_id=?,experiment_link=1 WHERE id=?", params![id, job])?;
        tx.execute(
            "UPDATE attempt SET machine_code=(SELECT code FROM machine WHERE id=attempt.machine_id)
             WHERE job_id=? AND purpose='solve' AND machine_code IS NULL",
            [job],
        )?;
    }
    let experiment = super::current(&tx, job)?.ok_or("The experiment link was not saved.")?;
    if !experiment.id.eq_ignore_ascii_case(number) {
        return Err(format!("{job} already belongs to {}.", experiment.id).into());
    }
    let display = &experiment.display_id;
    let message = if linked {
        format!("{job} already belongs to {display}.")
    } else if ctx.dry_run {
        format!("{job} would be linked to {display}. No files would change.")
    } else {
        format!("Linked {job} to {display}.")
    };
    if ctx.dry_run || linked {
        tx.rollback()?;
    } else {
        let event = history::record(&tx, by, "linked", &message, None)?;
        tx.execute("INSERT INTO event_job(event_id,job_id) VALUES (?,?)", params![event, job])?;
        tx.commit()?;
    }
    let data = json!({"id":job,"displayId":display,"experiment":experiment,"dryRun":ctx.dry_run});
    Ok(Report { message, data, code: 0, undo: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{experiments, shared::example};

    const BY: history::By = history::By { who: "test", command: None };

    #[test]
    fn preview_then_link_keeps_identity_scope_and_attempt_snapshot() -> Result<()> {
        let mut db = example::database();
        experiments::register(&db, "FN", "fan-noise")?;
        db.execute("INSERT INTO submission_source(submission_id,root) VALUES (1,'fan')", [])?;
        db.execute("UPDATE attempt SET machine_code=NULL WHERE job_id='J1'", [])?;
        let mut ctx = Context { project: "fan".into(), any: false, dry_run: true, session: None };
        let preview = link(&mut db, BY, "J1", "fn8.1.1", &ctx)?;
        assert_eq!(preview.data["displayId"], "FN8.1.1-W");
        assert!(experiments::current(&db, "J1")?.is_none());
        assert_eq!(experiments::next_round(&db, "FN")?, 1);
        ctx.dry_run = false;
        let result = link(&mut db, BY, "J1", "FN8.1.1", &ctx)?;
        assert_eq!(result.data["displayId"], "FN8.1.1-W");
        experiments::set_machine(&db, "win", "W2")?;
        assert_eq!(link(&mut db, BY, "J1", "FN8.1.1", &ctx)?.data, result.data);
        assert!(link(&mut db, BY, "J1", "FN8.2.1", &ctx).is_err());
        assert!(db.query_row(
            "SELECT dedup_scope='' AND latest=1 AND fingerprint='f1' AND submission_id=1
                AND (SELECT count(*) FROM event WHERE kind='linked')=1 FROM job WHERE id='J1'",
            [],
            |r| r.get::<_, bool>(0)
        )?);
        Ok(())
    }

    #[test]
    fn refuse_ambiguous_unfinished_foreign_and_inconsistent_jobs() -> Result<()> {
        let mut db = example::database();
        experiments::register(&db, "SC", "snap-clip")?;
        let ctx = Context::owner();
        for job in ["J2", "J2.2", "J2.3", "J999"] {
            assert!(link(&mut db, BY, job, "SC1.1.1", &ctx).is_err());
        }
        assert!(link(&mut db, BY, "J2.1", "SC1.1.1", &Context { any: false, ..ctx.clone() }).is_err());
        link(&mut db, BY, "J2.1", "SC1.1.1", &ctx)?;
        db.execute("UPDATE submission SET project='snap-clip' WHERE id=1", [])?;
        let error = link(&mut db, BY, "J1", "SC1.1.1", &ctx).unwrap_err();
        assert!(error.to_string().contains("different inputs"));
        assert!(experiments::current(&db, "J1")?.is_none());
        Ok(())
    }

    #[test]
    fn a_shared_root_or_any_cannot_link_another_named_project() -> Result<()> {
        let mut db = example::database();
        experiments::register(&db, "SC", "snap-clip")?;
        db.execute("INSERT INTO submission_source(submission_id,root) VALUES (1,'shared'),(2,'shared')", [])?;
        let ctx = Context { project: "shared".into(), any: false, ..Context::owner() };
        for context in [ctx, Context::owner()] {
            let error = link(&mut db, BY, "J1", "SC8.1.1", &context).unwrap_err().to_string();
            assert!(error.contains("fan-noise") && error.contains("snap-clip"));
        }
        assert!(experiments::current(&db, "J1")?.is_none());
        assert_eq!(experiments::next_round(&db, "SC")?, 1);
        Ok(())
    }

    #[test]
    fn never_guess_input_membership_or_replace_missing_hashes() -> Result<()> {
        let mut db = example::database();
        experiments::register(&db, "SC", "snap-clip")?;
        db.execute("UPDATE job SET script='Other.java' WHERE id='J2.3'", [])?;
        let ctx = Context::owner();
        assert!(link(&mut db, BY, "J2.1", "SC2.1.1", &ctx).is_err());
        db.execute("UPDATE job SET script='Clip.java' WHERE id='J2.3'", [])?;
        db.execute("UPDATE file SET state='missing',sha256=NULL WHERE submission_id=2 AND category='original'", [])?;
        assert!(link(&mut db, BY, "J2.1", "SC2.1.1", &ctx).is_err());
        assert!(experiments::current(&db, "J2.1")?.is_none());
        assert_eq!(experiments::next_round(&db, "SC")?, 1);
        Ok(())
    }
}
