//! Saved in the same transaction as the change. The engine never has to rediscover an end after a restart.
use crate::shared::{Result, now, seconds};
use comsolq_shared::words;
use rusqlite::{Connection, Transaction, params};
use serde::Serialize;
use std::collections::BTreeSet;

const HOLD: &str = "The first two runs failed for the same reason.";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Run {
    pub id: String,
    pub runtime: &'static str,
    pub state: String,
    pub ended_at: Option<f64>,
    pub error: Option<String>,
    #[serde(skip)]
    reason: Option<String>,
    pub note: Option<String>,
    pub paused: bool,
    pub why: Option<String>,
    pub params: serde_json::Value,
    pub files: i64,
    pub warnings: Vec<String>,
    pub start: Option<f64>,
}

pub(super) fn runs(db: &Connection, ids: &[String]) -> Result<Vec<Run>> {
    let mut query = db.prepare_cached(
        "SELECT j.id, j.script, state, ended_at, error_title, error_detail, note, paused_by, paused_why, params,
         (SELECT count(*) FROM file f WHERE f.submission_id=j.submission_id AND f.job_id=j.id
          AND f.category='results' AND f.state='ready') AS files,
         (SELECT json_group_array(CASE
             WHEN w.code='memory' AND w.cleared_at IS NOT NULL AND (a.ended_at IS NULL OR w.cleared_at<a.ended_at)
               THEN w.title||' Recovered.'
             WHEN w.code='memory' AND a.ended_at IS NOT NULL THEN w.title||' Attempt ended.'
             ELSE w.title END) FROM attempt a JOIN warning w ON w.attempt_id=a.id
          WHERE a.job_id=j.id AND w.told_at IS NULL) AS warnings,
         (SELECT min(started_at) FROM attempt WHERE job_id=j.id) AS start
         FROM json_each(?) ids JOIN job j ON j.id=ids.value ORDER BY ids.key",
    )?;
    let mut rows = query.query([serde_json::to_string(ids)?])?;
    let mut result = vec![];
    while let Some(r) = rows.next()? {
        let runtime = comsolq_shared::python::runtime(r.get::<_, String>("script")?);
        let python = runtime == "python";
        let reason: Option<String> = r.get("error_title")?;
        let detail: Option<String> = r.get("error_detail")?;
        let saved = detail.as_deref().and_then(super::memory_error::evidence);
        let error = match &saved {
            Some(saved) => Some(with_stage(saved.stage.as_deref(), &saved.memory.message_for(python))),
            None if python => reason.as_deref().map(|error| {
                let message = comsolq_engine::runs::worker::python::diagnostic(error)
                    .unwrap_or("Python failed. Check the run log for the cause.");
                with_stage(detail.as_deref(), message)
            }),
            None => reason.as_deref().map(|error| failure(error, detail.as_deref())),
        };
        result.push(Run {
            id: r.get("id")?,
            runtime,
            state: r.get("state")?,
            ended_at: r.get::<_, Option<i64>>("ended_at")?.map(seconds),
            error,
            // A different model in the same batch may still fit.
            reason: reason.filter(|_| saved.is_none()),
            note: r.get("note")?,
            paused: r.get::<_, Option<String>>("paused_by")?.is_some(),
            why: r.get("paused_why")?,
            params: serde_json::from_str(&r.get::<_, String>("params")?)?,
            files: r.get("files")?,
            warnings: serde_json::from_str(&r.get::<_, String>("warnings")?)?,
            start: r.get::<_, Option<i64>>("start")?.map(seconds),
        });
    }
    Ok(result)
}

// The original reason can be an arbitrary line from a script. It stays in show --log.
fn failure(error: &str, detail: Option<&str>) -> String {
    let message = match error {
        "The script did not print ALL DONE." => "The script did not print ALL DONE.",
        "The script did not print [config]." => "The script did not print [config].",
        _ if comsolq_engine::runs::logs::memory_failure(error).is_some() => {
            "Out of memory. Try a coarser mesh, symmetry or an iterative solver."
        }
        _ => "Check the run log for the cause.",
    };
    with_stage(detail, message)
}

fn with_stage(detail: Option<&str>, message: &str) -> String {
    match detail {
        Some(stage @ ("Stage: start." | "Stage: run." | "Stage: collect." | "Stage: check.")) => {
            format!("{stage} {message}")
        }
        _ => message.into(),
    }
}

fn quote(s: &str) -> String {
    let line: String = s.chars().filter(|c| !c.is_control()).take(400).collect();
    format!("{line:?}")
}

pub(super) fn summary(label: &str, runs: &[Run]) -> String {
    let count = |state: &str| runs.iter().filter(|r| r.state == state).count();
    let mut text = format!(
        "{label} has ended. {} of {} done, {} failed, {} stopped, {}.",
        count("done"),
        runs.len(),
        count("failed"),
        count("stopped"),
        words::plural(runs.iter().map(|r| r.files).sum::<i64>(), "file")
    );
    if let (Some(start), Some(end)) =
        (runs.iter().filter_map(|r| r.start).reduce(f64::min), runs.iter().filter_map(|r| r.ended_at).reduce(f64::max))
    {
        text.push_str(&format!(" It took {}.", words::span(end - start)));
    }
    for run in runs {
        if let Some(error) = &run.error {
            text.push_str(&format!("\n{} failed. {} {}", run.id, run.params, quote(error)));
        }
        if let Some(note) = &run.note {
            text.push_str(&format!("\n{} stopped. Note from the caller {}.", run.id, quote(note)));
        }
        for warning in &run.warnings {
            text.push_str(&format!("\n{} warning {}", run.id, quote(warning)));
        }
    }
    if count("done") > 0 {
        text.push_str(&format!("\nnext: comsolq fetch {label} --to DIR"));
    } else if let Some(r) = runs.iter().find(|r| r.error.is_some()) {
        text.push_str(&format!("\nnext: comsolq show {} --log", r.id));
    }
    text
}

fn ancestors(db: &Connection, ids: &[String]) -> Result<BTreeSet<i64>> {
    Ok(db
        .prepare_cached(
            "WITH RECURSIVE parents(submission_id,again_of) AS (
           SELECT submission_id,again_of FROM job WHERE id IN (SELECT value FROM json_each(?))
           UNION SELECT j.submission_id,j.again_of FROM job j JOIN parents p ON p.again_of=j.id
         ) SELECT DISTINCT submission_id FROM parents",
        )?
        .query_map([serde_json::to_string(ids)?], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Undo only the messages made untrue by putting this job back.
pub(super) fn withdraw(tx: &Transaction, job: &str) -> Result<()> {
    for sub in ancestors(tx, &[job.into()])? {
        tx.execute(
            "UPDATE message SET withdrawn_at=? WHERE submission_id=? AND withdrawn_at IS NULL
            AND (kind='ended' OR (kind='progress' AND instr(text,? || ' ')=1))",
            params![now(), sub, job],
        )?;
    }
    Ok(())
}

pub(super) fn reconsider(tx: &Transaction, ids: &[String]) -> Result<()> {
    for sub in ancestors(tx, ids)? {
        decision(tx, sub)?;
    }
    Ok(())
}

fn decision(tx: &Transaction, sub: i64) -> Result<()> {
    let (held, busy, open): (i64, bool, bool) = tx.query_row(
        "SELECT count(*) FILTER(WHERE paused_by='engine' AND paused_why=?2),
         count(*) FILTER(WHERE ended_at IS NULL AND paused_by IS NULL)>0,
         EXISTS(SELECT 1 FROM message WHERE submission_id=?1 AND kind='decision' AND withdrawn_at IS NULL)
         FROM job WHERE submission_id=?1",
        params![sub, HOLD],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if held > 0 && !busy {
        if !open {
            let text = format!(
                "J{sub}. {HOLD} {} paused. Use comsolq resume J{sub} or comsolq stop J{sub}.",
                words::plural(held, "run")
            );
            send(tx, sub, "decision", &text)?;
            tx.execute(
                "UPDATE job SET question_at=? WHERE submission_id=? AND paused_by='engine' AND paused_why=?",
                params![now(), sub, HOLD],
            )?;
        }
    } else if open {
        tx.execute(
            "UPDATE message SET withdrawn_at=? WHERE submission_id=? AND kind='decision' AND withdrawn_at IS NULL",
            params![now(), sub],
        )?;
    }
    Ok(())
}

fn hold(tx: &Transaction, sub: i64, batch: &[Run]) -> Result<()> {
    if batch.iter().any(|r| r.state == "done") {
        tx.execute(
            "UPDATE job SET paused_by=NULL,paused_why=NULL,question_at=NULL
            WHERE submission_id=? AND paused_by='engine' AND paused_why=?",
            params![sub, HOLD],
        )?;
    } else if batch.len() > 2 && batch.iter().any(|r| r.state == "waiting" && !r.paused) {
        let mut finished: Vec<_> = batch.iter().filter(|r| r.ended_at.is_some()).collect();
        finished.sort_by(|a, b| a.ended_at.partial_cmp(&b.ended_at).unwrap_or(std::cmp::Ordering::Equal));
        if let [a, b, ..] = finished.as_slice()
            && let Some(reason) = &a.reason
            && b.reason.as_ref() == Some(reason)
            && tx.execute(
                "UPDATE submission SET rest_held_at=? WHERE id=? AND rest_held_at IS NULL",
                params![now(), sub],
            )? > 0
        {
            tx.execute(
                "UPDATE job SET paused_by='engine',paused_why=? WHERE submission_id=?
                AND state='waiting' AND paused_by IS NULL",
                params![HOLD, sub],
            )?;
        }
    }
    decision(tx, sub)
}

fn send(tx: &Transaction, sub: i64, kind: &str, text: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO message (submission_id,kind,text,created_at)
        SELECT ?1,?2,?3,?4 WHERE NOT EXISTS (SELECT 1 FROM message WHERE submission_id=?1 AND kind=?2
        AND withdrawn_at IS NULL AND (kind='ended' OR text=?3))",
        params![sub, kind, text, now()],
    )?;
    Ok(())
}

/// An attempt ending and a waiting job being removed both go through this function.
pub fn ended(tx: &Transaction, job: &str) -> Result<()> {
    ends(tx, &[job.into()])
}

/// Removing a whole batch is one change. Read each affected submission only once.
pub(super) fn ends(tx: &Transaction, changed: &[String]) -> Result<()> {
    let members: BTreeSet<_> = changed.iter().collect();
    for sub in ancestors(tx, changed)? {
        let label = format!("J{sub}");
        let ids = super::selection::members(tx, &label)?;
        if !ids.iter().any(|id| members.contains(id)) {
            continue;
        }
        let batch = runs(tx, &ids)?;
        let count = batch.iter().filter(|r| r.ended_at.is_some()).count();
        hold(tx, sub, &batch)?;
        if count == batch.len() {
            send(tx, sub, "ended", &summary(&label, &batch))?;
        } else {
            let tell: String = tx.query_row("SELECT tell FROM submission WHERE id=?", [sub], |r| r.get(0))?;
            let recent: Vec<_> = batch.iter().filter(|r| members.contains(&r.id)).collect();
            if tell == "each" || (tell == "first" && count == recent.len()) {
                for run in recent {
                    send(tx, sub, "progress", &format!("{} {}. {count} of {} ended.", run.id, run.state, batch.len()))?;
                    if tell == "first" {
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}
