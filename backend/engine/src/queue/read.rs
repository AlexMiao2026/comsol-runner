use super::paused_by;
use crate::shared::{Result, seconds};
use comsolq_shared::queue::{Batch, Fixed, Gpu, Job, JobState, Param, Step};
use rusqlite::types::Type;
use rusqlite::{Connection, Error, Row};
use serde_json::{Map, Value};
use std::collections::HashMap;

/// How many recent ends to use when choosing whole submissions for the queue.
const ENDED: u32 = 60;

pub struct Queue {
    pub paused: bool,
    pub projects: Vec<String>,
    pub batches: Vec<Batch>,
    pub jobs: Vec<Job>,
}

pub fn read(db: &Connection) -> Result<Queue> {
    let mut query = db.prepare_cached("SELECT project FROM submission GROUP BY project ORDER BY min(id)")?;
    let projects = query.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;

    let mut query = db.prepare_cached(
        "WITH recent AS (
           SELECT submission_id FROM job WHERE ended_at IS NOT NULL AND latest = 1
           ORDER BY ended_at DESC, submission_id DESC, run DESC LIMIT ?
         ), shown AS (
           SELECT submission_id FROM job
           WHERE ended_at IS NULL AND (latest = 1 OR state IN ('running', 'stopping'))
           UNION SELECT submission_id FROM recent
         )
         SELECT j.*, s.name AS batch_name, s.project, s.agent,
                p.code AS project_code, e.round, e.task, e.parameter_set, e.task_key, e.parameter_key, a.machine_code,
                (SELECT count(*) FROM attempt WHERE job_id = j.id) AS attempts,
                (SELECT count(*) FROM attempt WHERE job_id=j.id AND retry_error IS NOT NULL) AS retries_used,
                a.machine_id, a.cores,
                CASE WHEN a.ended_at IS NULL THEN coalesce(a.initial_memory_mb,a.memory_mb) ELSE a.memory_mb END AS memory_mb,
                a.gpu, a.pid, a.started_at, a.steps_done, a.steps_total, a.percent, a.stage,
                (SELECT w.title FROM warning w WHERE w.attempt_id = a.id AND w.cleared_at IS NULL ORDER BY (w.code='memory') DESC,w.raised_at LIMIT 1) AS warning,
                (SELECT max(m.sent_at) FROM message m WHERE m.submission_id = s.id AND m.kind = 'ended' AND m.withdrawn_at IS NULL) AS told_at
         FROM shown JOIN job j ON j.submission_id = shown.submission_id
              AND (j.latest = 1 OR j.state IN ('running', 'stopping'))
         JOIN submission s ON s.id = j.submission_id
         LEFT JOIN experiment e ON e.id = j.experiment_id
         LEFT JOIN project_registry p ON p.id = e.project_id
         LEFT JOIN attempt a ON a.job_id = j.id AND a.purpose = 'solve'
              AND a.number = (SELECT max(number) FROM attempt WHERE job_id = j.id AND purpose = 'solve')
              AND (a.ended_at IS NULL OR (j.ended_at IS NOT NULL AND a.cutoff_id IS NULL))
         ORDER BY j.submission_id, j.run",
    )?;
    let mut batches: Vec<Batch> = Vec::new();
    let mut jobs = Vec::new();
    let mut rows = query.query([ENDED])?;
    while let Some(row) = rows.next()? {
        let job = job(row)?;
        if let Some(id) = &job.batch
            && batches.last().is_none_or(|b| b.id != *id)
        {
            batches.push(Batch { id: id.clone(), name: row.get("batch_name")? });
        }
        jobs.push(job);
    }
    name_what_differs(&mut jobs);
    Ok(Queue { paused: paused_by(db)?.is_some(), projects, batches, jobs })
}

pub(super) fn job_state(row: &Row) -> rusqlite::Result<JobState> {
    one_of(
        row,
        "state",
        &[
            ("waiting", JobState::Waiting),
            ("running", JobState::Running),
            ("stopping", JobState::Stopping),
            ("done", JobState::Done),
            ("failed", JobState::Failed),
            ("stopped", JobState::Stopped),
        ],
    )
}

fn job(row: &Row) -> Result<Job> {
    let gb = |mb: Option<u32>| mb.map(|mb| mb.div_ceil(1024));
    let text = |name: &str| row.get::<_, Option<String>>(name).map(Option::unwrap_or_default);
    let state = job_state(row)?;
    let detail = row.get::<_, Option<String>>("error_detail")?.and_then(crate::operations::error_stage);
    let error = [text("error_title")?, detail.unwrap_or_default()].join(" ");
    let file: String = row.get("script")?;
    let python = comsolq_shared::python::is_script(&file);
    let word = if python {
        ""
    } else {
        one_of(
            row,
            "kind",
            &[("sweep", "Frequency"), ("eigen", "Eigenvalue"), ("load", "Load step"), ("images", "Image")],
        )?
    };
    Ok(Job {
        experiment: crate::experiments::from_row(row)?,
        id: row.get("id")?,
        batch: if row.get::<_, u32>("run")? > 0 {
            Some(format!("J{}", row.get::<_, i64>("submission_id")?))
        } else {
            None
        },
        name: row.get("name")?,
        project: row.get("project")?,
        agent: row.get("agent")?,
        file,
        params: params(row, python)?,
        own: Vec::new(),
        state,
        attempts: row.get("attempts")?,
        retries: row.get("retry_limit")?,
        retries_used: row.get("retries_used")?,
        paused: row.get::<_, Option<String>>("paused_by")?.is_some(),
        priority: crate::shared::database::priority(row)?,
        restart_after: None,
        order: row.get("place")?,
        keep_model: if python { None } else { Some(row.get("keep_model")?) },
        set: Fixed {
            machine: row.get("asked_machine")?,
            cores: row.get("asked_cores")?,
            memory: gb(row.get("asked_memory_mb")?),
            gpu: row.get::<_, Option<bool>>("asked_gpu")?.map(|on| if on { Gpu::On } else { Gpu::Off }),
        },
        machine: row.get("machine_id")?,
        cores: row.get("cores")?,
        memory: gb(row.get("memory_mb")?),
        gpu: row.get::<_, Option<bool>>("gpu")?.unwrap_or(false),
        can_use_gpu: row.get("gpu_able")?,
        start: row.get::<_, Option<i64>>("started_at")?.map(seconds),
        end: row.get::<_, Option<i64>>("ended_at")?.map(seconds),
        percent: if state == JobState::Done { 100 } else { row.get::<_, Option<u8>>("percent")?.unwrap_or(0) },
        step: Step {
            word: word.into(),
            done: row.get::<_, Option<u32>>("steps_done")?.unwrap_or(0),
            total: row.get("steps_total")?,
        },
        stage: match (state, &*text("stage")?) {
            (JobState::Running, "start") if row.get::<_, Option<u32>>("pid")?.is_none() => "Preparing inputs".into(),
            (JobState::Running, "start") if !python => super::BUILDING.into(),
            (JobState::Running, "collect") => super::COLLECTING.into(),
            (JobState::Running, "check") => "Checking the files".into(),
            _ => String::new(),
        },
        in_use: None,
        why: text("paused_why")?,
        holds: vec![],
        error: error.trim_end().into(),
        warning: text("warning")?,
        log_offsets: [0; 2],
        log: Vec::new(),
        ended_at: row.get::<_, Option<i64>>("ended_at")?.map(seconds),
        told_at: row.get::<_, Option<i64>>("told_at")?.map(seconds),
    })
}

fn one_of<T: Copy>(row: &Row, column: &str, meanings: &[(&str, T)]) -> rusqlite::Result<T> {
    let word: String = row.get(column)?;
    let found = meanings.iter().find(|(name, _)| *name == word).map(|(_, value)| *value);
    found.ok_or_else(|| Error::InvalidColumnType(0, format!("{column} = {word}"), Type::Text))
}

/// `{"gap": "0.4[mm]"}` as gap and 0.4 mm, in the order in which they were given.
fn params(row: &Row, python: bool) -> rusqlite::Result<Vec<Param>> {
    let text: String = row.get("params")?;
    let values: Map<String, Value> =
        serde_json::from_str(&text).map_err(|error| Error::FromSqlConversionFailure(0, Type::Text, error.into()))?;
    let plain = |value: &Value| match value.as_str() {
        Some(text) if python => text.to_owned(),
        Some(text) => text.replace('[', " ").replace(']', ""),
        None => value.to_string(),
    };
    Ok(values.iter().map(|(name, value)| (name.clone(), plain(value))).collect())
}

/// The runs of a batch are told apart by the parameters, and maybe files, in which they differ.
fn name_what_differs(jobs: &mut [Job]) {
    let mut seen: HashMap<String, (Vec<Param>, String)> = HashMap::new();
    let mut differing: HashMap<String, Vec<String>> = HashMap::new();
    for job in jobs.iter() {
        let Some(batch) = &job.batch else { continue };
        let (params, file) = seen.entry(batch.clone()).or_insert_with(|| (job.params.clone(), job.file.clone()));
        let names = differing.entry(batch.clone()).or_default();
        let mut note = |name: &str| {
            if !names.iter().any(|n| n == name) {
                names.push(name.into());
            }
        };
        if *file != job.file {
            note("file");
        }
        job.params.iter().filter(|param| !params.contains(param)).for_each(|(name, _)| note(name));
    }
    for job in jobs {
        let names = job.batch.as_ref().and_then(|batch| differing.get(batch)).map_or(&[][..], Vec::as_slice);
        let value = |name: &String| {
            if name == "file" {
                Some(job.file.clone())
            } else {
                job.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
            }
        };
        job.own = names.iter().filter_map(|name| Some((name.clone(), value(name)?))).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::example;

    #[test]
    fn recent_and_live_batches_keep_their_older_runs() {
        let db = example::database();
        db.execute_batch(
            "INSERT INTO submission (id, name, project, agent, machine_id, folder, submitted_at)
               VALUES (3, 'Blade modes', 'fan-noise', 'Codex', 'win', 'J3', 100000);
             WITH RECURSIVE runs(n) AS (VALUES (1) UNION ALL SELECT n+1 FROM runs WHERE n < 100)
             INSERT INTO job (id, submission_id, run, name, script, kind, gpu_able, params, setup, fingerprint,
                              state, error_title, place, ended_at)
             SELECT 'J3.' || n, 3, n, 'Blade modes', 'Blade.java', 'eigen', 0, '{}', 's', 'blade' || n,
                    CASE WHEN n = 1 THEN 'failed' ELSE 'done' END,
                    CASE WHEN n = 1 THEN 'Did not converge' END, n, 100000 + n FROM runs;",
        )
        .unwrap();

        let queue = read(&db).unwrap();
        assert_eq!(queue.batches.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["J2", "J3"]);
        let ids: Vec<_> = queue.jobs.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(&ids[..3], ["J2.1", "J2.2", "J2.3"]);
        assert_eq!(ids[3..], (1..=100).map(|run| format!("J3.{run}")).collect::<Vec<_>>());
        assert_eq!(queue.jobs[3].state, JobState::Failed);
    }

    #[test]
    fn tied_ends_keep_the_newest_submissions_and_ignore_replaced_jobs() {
        let db = example::database();
        db.execute_batch(
            "UPDATE attempt SET ended_at = 99000 WHERE ended_at IS NULL;
             UPDATE job SET latest = 0, state = 'stopped', ended_at = 99000 WHERE ended_at IS NULL;
             WITH RECURSIVE ids(n) AS (VALUES (3) UNION ALL SELECT n+1 FROM ids WHERE n < 64)
             INSERT INTO submission (id, name, project, agent, machine_id, folder, submitted_at)
             SELECT n, 'Blade modes', 'fan-noise', 'Codex', 'win', 'J' || n, 100000 FROM ids;
             INSERT INTO job (id, submission_id, run, name, script, kind, gpu_able, params, setup, fingerprint,
                              state, place, ended_at, latest)
             SELECT folder, id, 0, name, 'Blade.java', 'eigen', 0, '{}', 's', folder, 'done', id, 110000, id <> 64
             FROM submission WHERE id >= 3 ORDER BY id DESC;",
        )
        .unwrap();

        let queue = read(&db).unwrap();
        assert!(queue.batches.is_empty());
        let ids: Vec<_> = queue.jobs.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, (4..=63).map(|id| format!("J{id}")).collect::<Vec<_>>());
    }

    #[test]
    fn a_replaced_run_keeps_its_booking_until_it_ends() {
        let db = example::database();
        db.execute("UPDATE job SET latest = 0 WHERE submission_id = 2", []).unwrap();
        for state in ["running", "stopping"] {
            db.execute("UPDATE job SET state = ? WHERE id = 'J2.2'", [state]).unwrap();
            let queue = read(&db).unwrap();
            assert_eq!(queue.jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["J1", "J2.2"]);
            assert_eq!(queue.jobs[1].cores, Some(8));
        }
        db.execute_batch(
            "UPDATE attempt SET ended_at = 99000 WHERE job_id = 'J2.2';
             UPDATE job SET state = 'stopped', ended_at = 99000 WHERE id = 'J2.2';",
        )
        .unwrap();
        assert_eq!(read(&db).unwrap().jobs.len(), 1);
    }

    #[test]
    fn a_shown_batch_excludes_replaced_runs() {
        let db = example::database();
        db.execute("UPDATE job SET latest = 0 WHERE id IN ('J2.1', 'J2.3')", []).unwrap();
        let queue = read(&db).unwrap();
        assert_eq!(queue.jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["J1", "J2.2"]);
    }

    #[test]
    fn jobs_come_with_their_last_start_and_what_makes_them_different() {
        let queue = read(&example::database()).unwrap();
        assert_eq!(queue.projects, ["fan-noise", "snap-clip"]);
        assert_eq!(queue.batches, [Batch { id: "J2".into(), name: "Clip stiffness".into() }]);
        let ids: Vec<_> = queue.jobs.iter().map(|j| (&*j.id, j.state, j.percent)).collect();
        assert_eq!(
            ids,
            [
                ("J1", JobState::Done, 100),
                ("J2.1", JobState::Done, 100),
                ("J2.2", JobState::Running, 40),
                ("J2.3", JobState::Waiting, 0)
            ]
        );

        let running = &queue.jobs[2];
        assert_eq!(running.params, [("gap".into(), "0.6 mm".into()), ("mesh".into(), "coarse".into())]);
        assert_eq!(running.own, [("gap".into(), "0.6 mm".into())]);
        assert_eq!((running.machine.as_deref(), running.cores, running.memory), (Some("win"), Some(8), Some(10)));
        assert_eq!(running.warning, "Takes longer than usual.");
        assert_eq!(queue.jobs[3].machine, None, "it has no place in the plan yet");
        assert!(!queue.paused);
    }
}
