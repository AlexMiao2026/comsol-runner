//! The live queue is deliberately short. Older jobs remain available by number and in the history.
use super::selection::{experiment_ids, inspect};
use crate::shared::{Result, now, seconds};
use comsolq_engine::runs::worker::log_lines;
use comsolq_shared::python::{PythonJob, runtime};
use comsolq_shared::work::{Context, Report};
use comsolq_shared::{State, words};
use rusqlite::{Connection, Row, params};
use serde_json::{Value, json};
use std::path::Path;

pub fn mine(db: &Connection, ctx: &Context) -> Result<Report> {
    let ids: Vec<String> = db
        .prepare_cached("SELECT 'J'||submission_id FROM submission_source WHERE root=? ORDER BY submission_id")?
        .query_map([&ctx.project], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Report { message: ids.join(", "), data: json!({"ids":ids}), code: 0, undo: None })
}

fn details(r: &Row) -> Result<Value> {
    let priority = crate::shared::database::priority(r)?;
    let file: String = r.get("script")?;
    let params: Value = serde_json::from_str(&r.get::<_, String>("params")?)?;
    let text = |name: &str| r.get::<_, Option<String>>(name);
    let time = |name: &str| r.get::<_, Option<i64>>(name).map(|v| v.map(seconds));
    let number = |name: &str| r.get::<_, Option<i64>>(name);
    let mut job = json!({
        "id":text("id")?, "name":text("name")?, "project":text("project")?, "file":file, "runtime":runtime(&file),
        "agent":text("agent")?, "state":text("state")?, "priority":priority, "params":params, "endedAt":time("ended_at")?,
        "error":text("error_title")?, "detail":text("error_detail")?.and_then(super::error_stage), "note":text("note")?,
        "machine":text("machine_id")?, "start":time("started_at")?, "cores":number("cores")?,
        "retries":number("retry_limit")?, "retriesUsed":number("retries_used")?,
        "requestedMemory":number("asked_memory_mb")?.map(|mb|mb as f64/1024.0),
        "initialMemory":number("initial_memory_mb")?.map(|mb|mb as f64/1024.0),
        "peakCommit":number("peak_reserved_mb")?.map(|mb|mb as f64/1024.0),
        "commitCap":number("commit_cap_mb")?.map(|mb|mb as f64/1024.0),
        "memory":number("memory_mb")?.map(|mb|mb as f64/1024.0), "peakMemory":number("peak_memory_mb")?.map(|mb|mb as f64/1024.0),
    });
    if let Some(python) = text("python")? {
        job["python"] = serde_json::to_value(serde_json::from_str::<PythonJob>(&python)?)?;
        job["cpuSeconds"] = json!(r.get::<_, Option<f64>>("cpu_seconds")?);
    }
    if let Some(experiment) = crate::experiments::from_row(r)? {
        job["displayId"] = json!(experiment.display_id);
        job["machineCode"] = json!(experiment.machine_code);
        job["attempt"] = json!(number("attempt_number")?);
        job["experiment"] = json!(experiment);
    }
    Ok(job)
}

fn label(job: &Value) -> String {
    let id = job["id"].as_str().unwrap_or_default();
    match job["displayId"].as_str() {
        Some(display) => format!("{display} ({id})"),
        None => id.to_owned(),
    }
}

fn description(job: &Value) -> String {
    let mut text = format!(
        "{} {}  {}  {}  {}",
        label(job),
        job["state"].as_str().unwrap_or_default(),
        job["name"].as_str().unwrap_or_default(),
        job["file"].as_str().unwrap_or_default(),
        job["params"]
    );
    text.push_str(&format!("  Retry {}/{}", job["retriesUsed"], job["retries"]));
    if let Some(environment) = job["python"]["environment"].as_str() {
        text.push_str(&format!("  Python environment {environment}"));
        if let Some(seconds) = job["cpuSeconds"].as_f64() {
            text.push_str(&format!("  {seconds:.3} CPU seconds"));
        }
    }
    let amount = |v: &Value| v.as_f64().map_or_else(|| "unavailable".into(), |n| format!("{:.0} MiB", n * 1024.));
    let requested = if job["requestedMemory"].is_null() { "Auto".into() } else { amount(&job["requestedMemory"]) };
    text.push_str(&format!("  RAM requested {requested}"));
    if job["start"].is_number() {
        text.push_str(&format!(
            ", at start {}, booked {}, live {}, peak {}. Commit live {}, peak {}, cap {}.",
            amount(&job["initialMemory"]),
            amount(&job["memory"]),
            amount(&job["inUse"]["memory"]),
            amount(&job["peakMemory"]),
            amount(&job["inUse"]["commit"]),
            amount(&job["peakCommit"]),
            amount(&job["commitCap"])
        ));
    }
    for key in ["error", "detail", "note"] {
        if let Some(line) = job[key].as_str() {
            text.push_str(&format!(" {line:?}"));
        }
    }
    text
}

pub fn history(
    db: &Connection,
    ctx: &Context,
    last: Option<u64>,
    project: Option<&str>,
    state: Option<&str>,
    search: Option<&str>,
    before: Option<(i64, i64)>,
) -> Result<Report> {
    let since = last.map_or(0, |s| now().saturating_sub(i64::try_from(s.saturating_mul(1000)).unwrap_or(i64::MAX)));
    let mine = project == Some(ctx.project.as_str());
    let selector = search.and_then(|query| query.strip_prefix("experiment:"));
    let ids = match selector.or_else(|| search.filter(|q| comsolq_shared::experiment::valid_selector(q))) {
        Some(query) => Some(serde_json::to_string(&experiment_ids(db, query)?)?),
        None => None,
    };
    // As in the live list, different runs may satisfy the state and search filters.
    // An exact run number also makes its superseded record visible.
    let mut query = db.prepare_cached(
        "WITH matches AS (SELECT key,value FROM json_each(?9)), shown AS (
           SELECT j.submission_id, max(j.ended_at) AS last_end
           FROM job j JOIN submission s ON j.submission_id=s.id LEFT JOIN submission_source x ON x.submission_id=s.id
           WHERE (j.latest=1 OR j.id=?5 COLLATE NOCASE OR j.id IN (SELECT value FROM matches))
             AND (NOT ?10 OR j.id IN (SELECT value FROM matches))
             AND (?2 IS NULL OR (CASE WHEN ?3 THEN x.root ELSE s.project END)=?2)
           GROUP BY j.submission_id
           HAVING last_end>=?1 AND (?6 IS NULL OR (last_end, j.submission_id) < (?6,?7))
             AND (?4 IS NULL OR max(j.state=?4 OR (?4='paused' AND j.paused_by IS NOT NULL)
                                   OR (?4='running' AND j.state='stopping')))
             AND (?5 IS NULL OR max(j.id IN (SELECT value FROM matches))
                  OR max(instr(lower(j.id||' '||j.name||' '||s.name||' '||j.script||' '||
                                              s.project||' '||j.params||' '||s.agent),lower(?5)))>0)
           ORDER BY last_end DESC,j.submission_id DESC LIMIT ?8
         )
         SELECT j.*,s.project,s.agent,
                (SELECT count(*) FROM attempt WHERE job_id=j.id AND retry_error IS NOT NULL) AS retries_used,a.machine_id,a.started_at,a.cores,a.memory_mb,a.initial_memory_mb,a.peak_memory_mb,a.peak_reserved_mb,a.commit_cap_mb,a.cpu_seconds,shown.last_end,
                p.code AS project_code,e.round,e.task,e.parameter_set,e.task_key,e.parameter_key,a.machine_code,a.number AS attempt_number
         FROM shown JOIN job j ON j.submission_id=shown.submission_id JOIN submission s ON s.id=j.submission_id
         LEFT JOIN experiment e ON e.id=j.experiment_id
         LEFT JOIN project_registry p ON p.id=e.project_id
         LEFT JOIN matches ON matches.value=j.id
         LEFT JOIN attempt a ON a.id=(SELECT id FROM attempt WHERE job_id=j.id AND purpose='solve' ORDER BY number DESC LIMIT 1)
              AND (a.ended_at IS NULL OR (j.ended_at IS NOT NULL AND a.cutoff_id IS NULL))
         WHERE (j.latest=1 OR j.id=?5 COLLATE NOCASE OR matches.key IS NOT NULL)
           AND (NOT ?10 OR (matches.key IS NOT NULL AND j.ended_at IS NOT NULL
                AND (?4 IS NULL OR j.state=?4)))
         ORDER BY CASE WHEN ?10 AND ?6 IS NULL THEN matches.key END,shown.last_end DESC,j.submission_id DESC,j.run"
    )?;
    const GROUPS: usize = 60;
    let limit = if before.is_some() { GROUPS as i64 + 1 } else { -1 };
    let mut rows = query.query(params![
        since,
        project,
        mine,
        state,
        search,
        before.map(|p| p.0),
        before.map(|p| p.1),
        limit,
        ids,
        selector.is_some()
    ])?;
    let mut cursor = None;
    let mut more = None;
    let mut groups = 0;
    let mut jobs = vec![];
    let mut lines = vec![];
    while let Some(r) = rows.next()? {
        if before.is_some() {
            let key = (r.get::<_, i64>("last_end")?, r.get::<_, i64>("submission_id")?);
            if cursor != Some(key) {
                if groups == GROUPS {
                    more = cursor;
                    break;
                }
                groups += 1;
                cursor = Some(key);
            }
            jobs.push(details(r)?);
            continue;
        }
        let job = details(r)?;
        let end = job["endedAt"].as_f64().map_or_else(|| "In progress".into(), words::stamp);
        lines.push(format!("{end}  {}", description(&job)));
        jobs.push(job);
    }
    if before.is_some() {
        return Ok(Report { message: String::new(), data: json!({"jobs":jobs,"before":more}), code: 0, undo: None });
    }
    if jobs.is_empty() {
        lines.push("No ended jobs match.".into());
    }
    Ok(Report { message: lines.join("\n"), data: json!({"jobs":jobs}), code: 0, undo: None })
}

fn log(r: &Row, count: u32) -> Result<Vec<String>> {
    let mut folder = std::path::PathBuf::from(r.get::<_, String>("folder")?).join("logs");
    if r.get::<_, u32>("run")? > 0 {
        folder.push(r.get::<_, String>("id")?);
    }
    let scratch: Option<String> = r.get("scratch")?;
    let source = scratch.as_deref().map(Path::new).unwrap_or(&folder);
    Ok(log_lines(source, count)?)
}

fn more(db: &Connection, id: &str, r: &Row, job: &mut Value, live_warning: Option<&str>) -> Result<Vec<String>> {
    let events: Vec<String> = db
        .prepare_cached(
            "SELECT e.time,e.who,e.text FROM event_job j JOIN event e ON e.id=j.event_id WHERE j.job_id=?
         ORDER BY e.id DESC LIMIT 20",
        )?
        .query_map([id], |r| {
            let text: String = r.get(2)?;
            let text = if text.contains("Uses ") && text.contains(" GB booked.") {
                text.replacen("Uses ", "Legacy memory reading (RAM or Commit unknown) · ", 1)
            } else {
                text
            };
            Ok(format!("{}  {}  {text}", words::stamp(seconds(r.get(0)?)), r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut warnings: Vec<String> = db
        .prepare_cached(
            "SELECT w.title||' '||w.advice FROM warning w JOIN attempt a ON a.id=w.attempt_id
         WHERE a.job_id=? AND w.cleared_at IS NULL ORDER BY w.raised_at",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some(warning) = live_warning.filter(|s| !s.is_empty() && !warnings.iter().any(|w| w.starts_with(*s))) {
        warnings.insert(0, warning.into());
    }
    let files: Vec<String> = db
        .prepare_cached(
            "SELECT category||'/'||path||'  '||state FROM file WHERE submission_id=? AND (job_id=? OR job_id IS NULL)",
        )?
        .query_map(params![r.get::<_, i64>("submission_id")?, id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    job["events"] = json!(events);
    job["warnings"] = json!(warnings);
    job["files"] = json!(files);
    job["folder"] = json!(r.get::<_, String>("folder")?);
    let mut lines = vec![format!(
        "Project {}, {}, priority {}.",
        r.get::<_, String>("project")?,
        r.get::<_, String>("agent")?,
        job["priority"].as_str().unwrap_or_default()
    )];
    if let Some(machine) = job["machine"].as_str() {
        lines.push(format!("{machine}, {} cores.", job["cores"]));
    }
    if let Some(end) = job["end"].as_f64() {
        lines.push(format!("Expected to finish at {}.", words::clock(end)));
    }
    for key in ["why", "memoryFrom"] {
        if let Some(text) = job[key].as_str().filter(|s| !s.is_empty()) {
            lines.push(text.to_owned());
        }
    }
    lines.extend(warnings);
    lines.push(format!("Files in {}", r.get::<_, String>("folder")?));
    lines.extend(files);
    lines.extend(events);
    Ok(lines)
}

pub fn show(
    db: &Connection,
    names: &[String],
    lines: Option<u32>,
    follow: bool,
    state: &State,
    readings: &crate::execution::live::Readings,
) -> Result<Report> {
    let ids = inspect(db, names)?;
    let single = ids.len() == 1;
    // A finished attempt may still have a control row while the helper waits for its receipt.
    let mut query=db.prepare_cached(
        "SELECT j.*,s.project,s.agent,
                (SELECT count(*) FROM attempt WHERE job_id=j.id AND retry_error IS NOT NULL) AS retries_used,s.folder,a.machine_id,a.started_at,a.cores,a.memory_mb,a.initial_memory_mb,a.peak_memory_mb,a.peak_reserved_mb,a.commit_cap_mb,a.cpu_seconds,
          p.code AS project_code,e.round,e.task,e.parameter_set,e.task_key,e.parameter_key,a.machine_code,a.number AS attempt_number,
          a.percent,a.stage,a.steps_done,a.steps_total,a.why,a.memory_from,c.folder AS scratch
         FROM json_each(?) ids JOIN job j ON j.id=ids.value JOIN submission s ON s.id=j.submission_id
         LEFT JOIN experiment e ON e.id=j.experiment_id
         LEFT JOIN project_registry p ON p.id=e.project_id
         LEFT JOIN attempt a ON a.id=(SELECT id FROM attempt WHERE job_id=j.id AND purpose='solve' ORDER BY number DESC LIMIT 1)
              AND (a.ended_at IS NULL OR (j.ended_at IS NOT NULL AND a.cutoff_id IS NULL))
         LEFT JOIN run_control c ON c.attempt_id=a.id AND a.ended_at IS NULL ORDER BY ids.key"
    )?;
    let mut rows = query.query([serde_json::to_string(&ids)?])?;
    let mut jobs = vec![];
    let mut text = vec![];
    let mut pending = false;
    while let Some(r) = rows.next()? {
        let id: String = r.get("id")?;
        let status: String = r.get("state")?;
        let stage = r.get::<_, Option<String>>("stage")?.unwrap_or_default();
        let percent = if status == "done" { 100 } else { r.get::<_, Option<u8>>("percent")?.unwrap_or_default() };
        let mut job = details(r)?;
        // Keep the command's stable stage code alongside the live display label.
        let display = state
            .jobs
            .iter()
            .find(|j| j.id == id && j.is_active())
            .map(|j| {
                let label = readings.stage(j).unwrap_or_else(|| j.stage.clone());
                if label.is_empty() && !j.is_python() && stage == "run" { "Solving".into() } else { label }
            })
            .filter(|s| !s.is_empty());
        job["stageLabel"] = json!(display);
        job["stage"] = json!(stage);
        job["percent"] = json!(percent);
        job["step"] =
            json!({"done":r.get::<_,Option<u32>>("steps_done")?,"total":r.get::<_,Option<u32>>("steps_total")?});
        pending |= job["endedAt"].is_null();
        if follow {
            if let Some(stage) = display.as_ref().filter(|_| percent == 0) {
                text.push(format!("{} {status} {stage}", label(&job)));
            } else {
                text.push(format!("{} {status} {stage} {}%", label(&job), percent / 10 * 10));
            }
        } else {
            let live = state.jobs.iter().find(|j| j.id == id);
            if let Some(live) = live {
                job["editState"] = json!(comsolq_shared::work::EditState::of(live));
                if !live.holds.is_empty() {
                    job["holds"] = json!(live.holds);
                }
                let fields = serde_json::to_value(live)?;
                for key in [
                    "set",
                    "keepModel",
                    "paused",
                    "end",
                    "gpu",
                    "inUse",
                    "why",
                    "machine",
                    "cores",
                    "memory",
                    "start",
                    "restartAfter",
                ] {
                    job[key] = fields[key].clone();
                }
            }
            if job["why"].as_str().is_none_or(str::is_empty) {
                job["why"] = json!(r.get::<_, Option<String>>("why")?);
            }
            job["memoryFrom"] = json!(r.get::<_, Option<String>>("memory_from")?);
            let mut line = description(&job);
            if status == "running" || status == "stopping" {
                if let Some(label) = display.as_ref().filter(|_| percent == 0) {
                    line.push_str(&format!("  {label}"));
                } else {
                    line.push_str(&format!("  {stage} {percent}%"));
                }
                if job["step"]["total"].is_number() {
                    line.push_str(&format!("  step {} of {}", job["step"]["done"], job["step"]["total"]));
                }
            }
            text.push(line);
            if single {
                text.extend(more(db, &id, r, &mut job, live.map(|j| j.warning.as_str()))?);
            }
            if let Some(live) = live {
                if !single && !live.holds.is_empty() {
                    text.push(live.why.clone());
                }
                text.extend(live.holds.iter().map(|hold| hold.detail(state)));
            }
            if let Some(count) = lines
                && (single || status == "failed")
            {
                let current = r
                    .get::<_, Option<i64>>("started_at")?
                    .filter(|_| status == "running" || status == "stopping")
                    .and_then(|start| readings.log(&id, start, count));
                let log = match current {
                    Some(lines) => lines,
                    None => log(r, count)?,
                };
                job["log"] = json!(log);
                text.extend(log);
            }
        }
        jobs.push(job);
    }
    if !follow && pending {
        let wait = if names.iter().all(|name| comsolq_shared::work::valid_job_id(name)) { names } else { &ids };
        text.push(format!("next: comsolq wait {}", wait.join(" ")));
    }
    Ok(Report {
        message: text.join("\n"),
        data: json!({"jobs":jobs}),
        code: if follow && pending { 4 } else { 0 },
        undo: None,
    })
}
