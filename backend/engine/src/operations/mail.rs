//! Wait checks once. The command watches the engine between checks, including across a timeout.
use super::{Delivery, delivery, messages, select};
use crate::shared::{Result, now};
use comsolq_shared::State;
use comsolq_shared::work::{Context, Report};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::json;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: i64,
    submission: String,
    kind: String,
    text: String,
    read: bool,
    sent: bool,
    own: bool,
    #[serde(skip)]
    session: Option<String>,
}

fn available(
    db: &Connection,
    context: &Context,
    wait: Option<&[String]>,
    all: bool,
    delivery: &Delivery,
) -> Result<Vec<Message>> {
    let week = now() - 7 * 86_400_000;
    let named = wait.unwrap_or_default();
    let handoff = wait.is_none() && context.session.as_deref().is_some_and(delivery::agent);
    let mut mail = db
        .prepare_cached(
            "WITH mail AS (
           SELECT m.*, 'J'||s.id AS label, s.session, x.root,
              (s.session IS ?1 AND x.root IS ?2) AS own
           FROM message m JOIN submission s ON s.id=m.submission_id
           LEFT JOIN submission_source x ON x.submission_id=s.id
           WHERE m.withdrawn_at IS NULL
         )
         SELECT * FROM mail WHERE
           ((?3 AND own) OR (?7 AND root IS ?2 AND read_at IS NULL AND created_at<=?8)
             OR (label IN (SELECT value FROM json_each(?4)) AND (own OR kind='decision'))
             OR (kind='warning' AND own AND EXISTS (
               SELECT 1 FROM json_each(?4) WHERE instr(mail.text, value||' ')=1))
             OR (kind='decision' AND EXISTS (
               SELECT 1 FROM json_each(?4) ids JOIN job j ON j.id=ids.value
               WHERE j.submission_id=mail.submission_id AND j.question_at IS NOT NULL)))
           AND (read_at IS NULL OR (?5 AND read_at>=?6) OR (NOT ?3 AND kind='decision'))
         ORDER BY id",
        )?
        .query_map(
            params![
                context.session,
                context.project,
                named.is_empty(),
                serde_json::to_string(named)?,
                all,
                week,
                handoff,
                now() - delivery::INACTIVE_MS
            ],
            |r| {
                Ok(Message {
                    id: r.get("id")?,
                    submission: r.get("label")?,
                    kind: r.get("kind")?,
                    text: r.get("text")?,
                    read: r.get::<_, Option<i64>>("read_at")?.is_some(),
                    sent: r.get::<_, Option<i64>>("sent_at")?.is_some(),
                    own: r.get("own")?,
                    session: r.get("session")?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    mail.retain(|m| {
        if delivery.taken(m.id) {
            return false;
        }
        if wait.is_some() {
            return true;
        }
        let sender = m.session.as_deref();
        (m.own || sender.is_some_and(|s| delivery.handoff(s)))
            && !delivery.reserved(sender, &context.project, &m.submission)
    });
    Ok(mail)
}

fn lines(mail: &[Message]) -> String {
    mail.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")
}

// Receipts count the printed messages in order. Only repeat summaries that have no unread end message.
fn completed(
    db: &Connection,
    ctx: &Context,
    jobs: &[String],
    mail: &[Message],
    runs: &[messages::Run],
) -> Result<String> {
    let mut text = lines(mail);
    let missing: Vec<_> =
        jobs.iter().filter(|job| !mail.iter().any(|m| m.kind == "ended" && m.submission == **job)).cloned().collect();
    if !missing.is_empty() {
        let other;
        let runs = if missing.len() == jobs.len() {
            runs
        } else {
            other = messages::runs(db, &select(db, &missing, ctx, false)?)?;
            &other
        };
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&messages::summary(&missing.join(" "), runs));
    }
    Ok(text)
}

pub fn inbox(db: &Connection, ctx: &Context, all: bool, delivery: &mut Delivery) -> Result<Report> {
    let mail = available(db, ctx, None, all, delivery)?;
    let message = if mail.is_empty() { "No messages.".into() } else { lines(&mail) };
    let mut report = Report { message, data: json!({"messages":mail}), code: 0, undo: None };
    delivery.claim(ctx, None, false, "inbox", mail.iter().filter(|m| !m.read).map(|m| m.id).collect(), &mut report);
    Ok(report)
}

fn session_jobs(db: &Connection, ctx: &Context) -> Result<Vec<String>> {
    Ok(db
        .prepare_cached(
            "SELECT 'J'||s.id FROM submission s LEFT JOIN submission_source x ON x.submission_id=s.id
         WHERE s.session IS ?1 AND x.root IS ?2 AND
           (EXISTS(SELECT 1 FROM job j WHERE j.submission_id=s.id AND j.ended_at IS NULL)
            OR EXISTS(SELECT 1 FROM message m WHERE m.submission_id=s.id AND read_at IS NULL AND withdrawn_at IS NULL))
         ORDER BY s.id",
        )?
        .query_map(params![ctx.session, ctx.project], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// RAM overruns are reported while the job runs. A stuck run can block all the waiting ones.
pub fn alerts(db: &mut Connection) -> Result<()> {
    let tx = db.transaction()?;
    let mut query = tx.prepare_cached(
        "WITH running AS (
             SELECT j.id,j.submission_id,a.id AS attempt,
               EXISTS(SELECT 1 FROM warning WHERE attempt_id=a.id AND code='quiet' AND cleared_at IS NULL) AS stuck
             FROM job j JOIN attempt a ON a.job_id=j.id AND a.ended_at IS NULL
             WHERE j.state='running' AND a.frozen_at IS NULL
         )
         SELECT r.id,r.submission_id,r.attempt,w.code,w.title,w.advice FROM running r JOIN warning w ON w.attempt_id=r.attempt
         WHERE w.cleared_at IS NULL AND w.told_at IS NULL AND (
           w.code='memory' OR (w.code='quiet' AND NOT EXISTS(SELECT 1 FROM running b WHERE b.submission_id=r.submission_id AND NOT b.stuck))
           OR (w.code IN ('gpu','converge','disk') AND NOT EXISTS(
              SELECT 1 FROM job j WHERE j.submission_id=r.submission_id AND j.ended_at IS NULL AND j.id<>r.id)))"
    )?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let sub: i64 = r.get(1)?;
        let attempt: i64 = r.get(2)?;
        let code: String = r.get(3)?;
        let text = format!("{id} warning. {} {}", r.get::<_, String>(4)?, r.get::<_, String>(5)?);
        tx.execute(
            "UPDATE warning SET told_at=max(raised_at,?) WHERE attempt_id=? AND code=?",
            params![now(), attempt, code],
        )?;
        tx.execute(
            "INSERT INTO message(submission_id,kind,text,created_at) VALUES(?,'warning',?,?)",
            params![sub, text, now()],
        )?;
    }
    drop(rows);
    drop(query);
    Ok(tx.commit()?)
}

pub fn wait(
    db: &Connection,
    ctx: &Context,
    jobs: &[String],
    wake: bool,
    state: &State,
    delivery: &mut Delivery,
) -> Result<Report> {
    let selected = if jobs.is_empty() { session_jobs(db, ctx)? } else { jobs.to_vec() };
    let ids = if selected.is_empty() { vec![] } else { select(db, &selected, ctx, false)? };
    let mut mail = available(db, ctx, Some(jobs), false, delivery)?;
    if wake {
        if !jobs.is_empty() {
            return Err("Use wait --wake on its own.".into());
        }
        if ctx.dry_run
            || !ctx.session.as_deref().is_some_and(|s| s.strip_prefix("claude:").is_some_and(|id| !id.is_empty()))
        {
            return Ok(Report {
                message: String::new(),
                data: json!({"pending":false,"messages":[]}),
                code: 0,
                undo: None,
            });
        }
        let reserved = |label: &str| delivery.reserved(ctx.session.as_deref(), &ctx.project, label);
        mail.retain(|m| m.own && !m.sent && !reserved(&m.submission));
        for m in &mut mail {
            m.text = delivery::notice(&m.submission, &m.kind);
        }
        let pending = mail.is_empty()
            && selected.iter().any(|job| !reserved(job))
            && messages::runs(db, &ids)?
                .iter()
                .any(|r| r.ended_at.is_none() && !reserved(r.id.split('.').next().unwrap_or_default()));
        let code = if pending {
            4
        } else if mail.is_empty() {
            0
        } else {
            2
        };
        let mut report =
            Report { message: lines(&mail), data: json!({"pending":pending,"messages":mail}), code, undo: None };
        delivery.claim(ctx, None, false, "woken", mail.iter().map(|m| m.id).collect(), &mut report);
        return Ok(report);
    }
    let runs = messages::runs(db, &ids)?;
    let done = !runs.is_empty() && runs.iter().all(|r| r.ended_at.is_some());
    let code = if done {
        if runs.iter().any(|r| r.state == "failed") {
            1
        } else if runs.iter().any(|r| r.state == "stopped") {
            3
        } else {
            0
        }
    } else if mail.iter().any(|m| matches!(m.kind.as_str(), "decision" | "warning")) {
        6
    } else {
        4
    };
    // An explicit wait for several jobs waits for all of them. Progress is opt-in.
    if !done && !jobs.is_empty() {
        mail.retain(|m| m.kind != "ended");
    }
    let pending = code == 4 && mail.is_empty();
    let message = if done && !jobs.is_empty() {
        completed(db, ctx, jobs, &mail, &runs)?
    } else if !mail.is_empty() {
        lines(&mail)
    } else if runs.is_empty() {
        "No unread messages or active jobs in this session.".into()
    } else {
        runs.iter()
            .map(|r| {
                let why = state.jobs.iter().find(|j| j.id == r.id).map_or("", |j| j.why.as_str());
                format!("{} {} {why}", r.id, r.state).trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut report = Report { message, data: json!({"pending":pending,"jobs":runs,"messages":mail}), code, undo: None };
    let ids = mail.iter().filter(|m| m.own && !m.read).map(|m| m.id).collect();
    delivery.claim(ctx, Some(jobs), pending, "wait", ids, &mut report);
    Ok(report)
}
