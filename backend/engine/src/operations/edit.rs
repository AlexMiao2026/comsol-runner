//! One transaction for the selected runs, the event and any end messages.
use super::selection::{MachineMatch, choices_for};
use super::{KIND, messages, select};
use crate::engine;
use crate::shared::{Result, history, now};
use comsolq_shared::State;
use comsolq_shared::queue::{Fixed, Gpu, Priority};
use comsolq_shared::work::{Action, Changes, Context, EditState, Place, Report, Request, WaitingOrder};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Row {
    id: String,
    state: String,
    attempts: i64,
    #[serde(default = "comsolq_shared::queue::default_retries")]
    retries: u32,
    latest: bool,
    gpu_able: bool,
    priority: u8,
    place: i64,
    fixed: Fixed,
    #[serde(default)]
    python: bool,
    keep: bool,
    paused: Option<String>,
    why: Option<String>,
    question: Option<i64>,
    end: Option<i64>,
    note: Option<String>,
}

impl Row {
    fn read(db: &Connection, id: &str) -> Result<Self> {
        Ok(db
            .prepare_cached(
                "SELECT *, (SELECT count(*) FROM attempt WHERE job_id = j.id) AS attempts FROM job j WHERE id = ?",
            )?
            .query_row([id], |r| {
                Ok(Self {
                    id: id.to_owned(),
                    state: r.get("state")?,
                    attempts: r.get("attempts")?,
                    retries: r.get("retry_limit")?,
                    latest: r.get("latest")?,
                    gpu_able: r.get("gpu_able")?,
                    priority: r.get("priority")?,
                    place: r.get("place")?,
                    fixed: Fixed {
                        machine: r.get("asked_machine")?,
                        cores: r.get("asked_cores")?,
                        memory: r.get::<_, Option<u32>>("asked_memory_mb")?.map(|mb| mb.div_ceil(1024)),
                        gpu: r.get::<_, Option<bool>>("asked_gpu")?.map(|on| if on { Gpu::On } else { Gpu::Off }),
                    },
                    python: comsolq_shared::python::is_script(r.get::<_, String>("script")?),
                    keep: r.get("keep_model")?,
                    paused: r.get("paused_by")?,
                    why: r.get("paused_why")?,
                    question: r.get("question_at")?,
                    end: r.get("ended_at")?,
                    note: r.get("note")?,
                })
            })?)
    }

    fn save(&self, tx: &Transaction) -> Result<()> {
        let result = tx
            .prepare_cached(
                "UPDATE job SET state=?, priority=?, place=?, asked_machine=?, asked_cores=?, asked_memory_mb=?,
             asked_gpu=?, keep_model=?, retry_limit=?, paused_by=?, paused_why=?, question_at=?, ended_at=?, note=? WHERE id=?",
            )?
            .execute(params![
                self.state,
                self.priority,
                self.place,
                self.fixed.machine,
                self.fixed.cores,
                self.fixed.memory.map(|gb| i64::from(gb) * 1024),
                self.fixed.gpu.map(|g| g == Gpu::On),
                self.keep,
                self.retries,
                self.paused,
                self.why,
                self.question,
                self.end,
                self.note,
                self.id
            ]);
        if let Err(rusqlite::Error::SqliteFailure(error, _)) = &result
            && error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
        {
            return Err(format!("{} would repeat existing work on that computer. No jobs changed.", self.id).into());
        }
        result?;
        Ok(())
    }

    fn set(&mut self, db: &Connection, change: &Changes, matching: MachineMatch) -> Result<()> {
        if self.state == "waiting" {
            if change.machine.is_some() || change.cores.is_some() || change.memory.is_some() || change.gpu.is_some() {
                self.fixed = choices_for(db, change, &self.fixed, self.gpu_able, matching)?;
            }
            if let Some(limit) = change.retries {
                let used: u32 = db.query_row(
                    "SELECT count(*) FROM attempt WHERE job_id=? AND retry_error IS NOT NULL",
                    [&self.id],
                    |r| r.get(0),
                )?;
                if limit < used {
                    return Err(format!(
                        "{} already queued {used} retries. Stop the job to cancel a pending retry.",
                        self.id
                    )
                    .into());
                }
                self.retries = limit;
            }
            if let Some(priority) = change.priority {
                self.priority = crate::shared::database::priority_code(priority);
            }
        }
        if let Some(keep) = change.keep_model {
            self.keep = keep;
        }
        Ok(())
    }

    fn check_edit(&self, db: &Connection, seen: &EditState, change: &Changes) -> Result<()> {
        let keep_only =
            change.keep_model.is_some() && *change == Changes { keep_model: change.keep_model, ..Changes::default() };
        let current = if !self.latest {
            "is no longer current".into()
        } else if self.end.is_some() || json!(seen.state) != self.state || (self.state != "waiting" && !keep_only) {
            format!("is now {}", self.state)
        } else if seen.attempts != self.attempts {
            format!("has started another attempt and is now {}", self.state)
        } else if change.retries.is_some() && seen.retries != Some(self.retries) {
            format!("now allows {} retries", self.retries)
        } else if change.cores.is_some() && seen.set.cores != self.fixed.cores {
            self.fixed.cores.map_or_else(
                || "now has cores set to auto".into(),
                |n| format!("now requests {}", comsolq_shared::words::plural(n, "core")),
            )
        } else if change.memory.is_some() && seen.set.memory != self.fixed.memory {
            self.fixed.memory.map_or_else(|| "now has memory set to auto".into(), |gb| format!("now requests {gb} GB"))
        } else if change.machine.is_some() && seen.set.machine != self.fixed.machine {
            format!("now targets {}", self.fixed.machine.as_deref().unwrap_or("any computer"))
        } else if change.gpu.is_some() && seen.can_use_gpu != self.gpu_able {
            if self.gpu_able { "can now use the GPU".into() } else { "can no longer use the GPU".into() }
        } else if change.gpu.is_some() && seen.set.gpu != self.fixed.gpu {
            let gpu = match self.fixed.gpu {
                None => "auto",
                Some(Gpu::On) => "on",
                Some(Gpu::Off) => "off",
            };
            format!("now has GPU set to {gpu}")
        } else if change.priority.is_some() && crate::shared::database::priority_code(seen.priority) != self.priority {
            let priority =
                db.query_row("SELECT priority FROM job WHERE id=?", [&self.id], crate::shared::database::priority)?;
            format!("now has {priority:?} priority")
        } else if change.keep_model.is_some() && seen.keep_model != Some(self.keep) {
            format!("now has Keep model {}", if self.keep { "on" } else { "off" })
        } else {
            return Ok(());
        };
        Err(format!("{} {current}. No jobs changed. Review the current values and try again.", self.id).into())
    }
}

fn selected(tx: &Transaction, action: &Action, context: &Context) -> Result<Vec<String>> {
    match action {
        Action::Stop { mine: true, jobs, .. } => {
            if !jobs.is_empty() {
                return Err("Name jobs or use --mine.".into());
            }
            Ok(tx
                .prepare_cached(
                    "SELECT j.id FROM submission_source x JOIN job j ON x.submission_id = j.submission_id
                 WHERE x.root=? AND j.ended_at IS NULL ORDER BY j.submission_id, j.run",
                )?
                .query_map([&context.project], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        }
        Action::Stop { jobs, .. } | Action::Move { jobs, expected: Some(_), .. } => {
            super::select_current(tx, jobs, context)
        }
        Action::GuardedSet { expected, .. } => {
            let ids: Vec<_> = expected.iter().map(|job| job.id.clone()).collect();
            // A batch label can expand to runs the editor never saw. Duplicate IDs also lose their pairing.
            if super::select_current(tx, &ids, context)? != ids {
                return Err("Choose each exact run once. No jobs changed.".into());
            }
            Ok(ids)
        }
        Action::Set { jobs, .. } | Action::Move { jobs, .. } | Action::Pause { jobs, .. } => {
            select(tx, jobs, context, true)
        }
        _ => Err("This command cannot change jobs.".into()),
    }
}

#[derive(Default)]
struct Reorder {
    shifted: Vec<(String, i64, i64)>,
    position: usize,
}

/// Insert the runs as one group, in their existing queue order, at the priority of their new neighbours.
fn reorder(
    tx: &Transaction,
    context: &Context,
    jobs: &mut [Row],
    place: &Place,
    priority: Option<Priority>,
) -> Result<Reorder> {
    let ids: HashSet<_> = jobs.iter().map(|r| r.id.clone()).collect();
    let mut rest: Vec<_> = tx
        .prepare_cached(
            "SELECT id, priority, place, state='waiting' FROM job WHERE ended_at IS NULL
             ORDER BY priority, place, submission_id, run",
        )?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u8>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|r| !ids.contains(&r.0))
        .collect();
    let at = match place {
        Place::First => rest.iter().position(|r| r.3).unwrap_or(rest.len()),
        Place::Last => rest.len(),
        Place::Before(anchor) | Place::After(anchor) => {
            let target: HashSet<_> = select(tx, std::slice::from_ref(anchor), context, false)?.into_iter().collect();
            if !ids.is_disjoint(&target) {
                return Err("Choose a different job as the new place.".into());
            }
            let matches = |r: &(String, u8, i64, bool)| r.3 && target.contains(&r.0);
            if matches!(place, Place::Before(_)) {
                rest.iter().position(matches)
            } else {
                rest.iter().rposition(matches).map(|i| i + 1)
            }
            .ok_or_else(|| format!("{anchor} is not waiting."))?
        }
    };
    let rest_position = rest[..at].iter().filter(|r| r.3).count();
    let highest = rest[..at].iter().rfind(|r| r.3).map_or(0, |r| r.1);
    let lowest = rest[at..].iter().find(|r| r.3).map_or(3, |r| r.1);
    let explicit = priority.map(crate::shared::database::priority_code);
    if explicit.is_some_and(|level| !(highest..=lowest).contains(&level)) {
        return Err("That place belongs to a different priority.".into());
    }
    if explicit.is_none() && lowest == 0 && jobs.iter().any(|row| row.priority != 0) {
        return Err("Choose Cutoff explicitly to move ahead of a Cutoff job.".into());
    }
    jobs.sort_by_key(|r| (r.priority, r.place));
    for row in jobs.iter_mut() {
        row.priority = explicit.unwrap_or_else(|| row.priority.clamp(highest, lowest));
    }
    // A running job can return after Cutoff. Keep it in order among its peers,
    // and reuse each tier's places so a move never renumbers unrelated tiers.
    rest.splice(at..at, jobs.iter().map(|row| (row.id.clone(), row.priority, row.place, true)));
    rest.sort_by_key(|row| row.1);
    let mut places: Vec<_> = rest.iter().map(|r| (r.1, r.2)).collect();
    places.sort_unstable();
    let mut moved = jobs.iter_mut().peekable();
    let mut shifted = Vec::new();
    for ((id, _, old, _), (_, new)) in rest.into_iter().zip(places) {
        if let Some(row) = moved.next_if(|row| row.id == id) {
            row.place = new;
        } else if old != new {
            tx.prepare_cached("UPDATE job SET place=? WHERE id=?")?.execute(params![new, id])?;
            shifted.push((id, old, new));
        }
    }
    Ok(Reorder { shifted, position: 1 + rest_position })
}

pub fn change(
    db: &mut Connection,
    by: history::By,
    request: &Request,
    state: &State,
    inputs: &comsolq_engine::schedule::Inputs,
) -> Result<Report> {
    // Recheck on drop because the window can lag behind the queue.
    if let Action::Move { expected: Some(before), .. } = &request.action
        && *before != WaitingOrder::of(state)
    {
        return Err("The queue changed. Move the job again.".into());
    }
    let tx = db.transaction()?;
    let ids = selected(&tx, &request.action, &request.context)?;
    let mut jobs = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        let row = Row::read(&tx, id)?;
        if let Action::Set { change, .. } | Action::GuardedSet { change, .. } = &request.action
            && change.keep_model.is_some()
            && row.python
        {
            return Err(format!("{id} runs Python. Keep model applies only to COMSOL. No jobs changed.").into());
        }
        let applicable =
            match &request.action {
                Action::GuardedSet { expected, change } => {
                    row.check_edit(&tx, &expected[index], change)?;
                    true
                }
                Action::Move { expected: Some(_), .. } if row.state != "waiting" => {
                    return Err(format!("{id} is no longer waiting. No jobs were moved.").into());
                }
                Action::Stop { waiting_only: true, .. } if row.state != "waiting" => {
                    return Err(format!("{id} is no longer waiting. No jobs were removed.").into());
                }
                Action::Stop { keep, .. } => row.end.is_none()
                    && (row.state != "stopping"
                        || !keep
                        || tx
                            .prepare_cached(
                                "SELECT 1 FROM attempt WHERE job_id=? AND ended_at IS NULL AND cutoff_id IS NOT NULL",
                            )?
                            .exists([id])?),
                Action::Set { change, .. } if change.keep_model.is_some() => row.end.is_none(),
                _ => row.state == "waiting",
            };
        if applicable {
            jobs.push(row);
        }
    }
    if jobs.is_empty() {
        return Err("No selected job can be changed. To change a running job use comsolq again.".into());
    }
    let mut reordered = Reorder::default();
    let mut removed = vec![];
    let mut undoable = vec![];
    let mut changed = vec![];
    let mut stop_python = false;
    let mut stop_comsol = false;
    let time = now();
    let verb = match &request.action {
        Action::Move { place, priority, .. } => {
            reordered = reorder(&tx, &request.context, &mut jobs, place, *priority)?;
            "Moved"
        }
        Action::Set { change, .. } | Action::GuardedSet { change, .. } if *change != Changes::default() => "Changed",
        Action::Pause { paused, .. } => {
            if *paused {
                "Paused"
            } else {
                "Resumed"
            }
        }
        Action::Stop { .. } => "Requested a stop for",
        _ => return Err("Name a setting to change.".into()),
    };
    for mut row in jobs {
        let was = Row::read(&tx, &row.id)?;
        let mut forced = false;
        match &request.action {
            Action::Set { change, .. } => row.set(&tx, change, MachineMatch::NameOrId)?,
            Action::GuardedSet { change, .. } => row.set(&tx, change, MachineMatch::ExactId)?,
            Action::Move { machine, .. } => {
                row.set(&tx, &Changes { machine: machine.clone(), ..Changes::default() }, MachineMatch::NameOrId)?
            }
            Action::Pause { paused, .. } => {
                if *paused != row.paused.is_some() {
                    row.paused = paused.then(|| by.who.to_string());
                    row.why = None;
                    row.question = None;
                }
            }
            Action::Stop { keep, note, .. } => {
                row.note = note.clone().or(row.note);
                if row.state == "waiting" {
                    row.state = "stopped".into();
                    row.end = Some(time);
                    row.paused = None;
                    row.why = None;
                    row.question = None;
                    removed.push(row.id.clone());
                } else {
                    row.state = "stopping".into();
                    stop_python |= row.python;
                    stop_comsol |= !row.python;
                    // A Cutoff has already sent the immediate stop. Make it final without
                    // dropping the handover and letting the scheduler stop another worker.
                    forced = tx.execute(
                        "UPDATE job_input SET force_stop=1 WHERE job_id=?1 AND force_stop=0
                         AND (?2 OR EXISTS (SELECT 1 FROM attempt WHERE job_id=?1
                                             AND ended_at IS NULL AND cutoff_id IS NOT NULL))",
                        params![row.id, row.python || !keep],
                    )? > 0;
                }
            }
            _ => unreachable!(),
        }
        if row.python && row.fixed != was.fixed {
            let python = inputs
                .jobs
                .get(&row.id)
                .and_then(|demand| demand.python.as_ref())
                .ok_or_else(|| format!("Missing Python settings for {}.", row.id))?;
            super::python_target(&tx, python, &row.fixed, state)?;
        }
        if row != was || forced {
            row.save(&tx)?;
            changed.push(row.id.clone());
            if was.state == "waiting" && (row.end.is_none() || was.attempts == 0) {
                undoable.push((was, row));
            }
        }
    }
    if changed.is_empty() {
        return Ok(Report { message: "Nothing changed.".into(), data: json!({"jobs":[]}), code: 0, undo: None });
    }
    match removed.as_slice() {
        [] => {}
        [id] => super::ended(&tx, id)?,
        _ => messages::ends(&tx, &removed)?,
    }
    if matches!(request.action, Action::Pause { .. }) {
        messages::reconsider(&tx, &changed)?;
    }
    let mut text = format!("{verb} {}.", changed.join(", "));
    if let Action::Move { priority: Some(Priority::Cutoff), .. } = &request.action {
        text.push(' ');
        text.push_str(comsolq_shared::work::CUTOFF_WARNING);
    }
    if let Action::Stop { keep, .. } = &request.action {
        if !removed.is_empty() {
            text.push_str(&format!(" Removed {} from the queue.", removed.join(", ")));
        }
        if stop_python {
            text.push_str(" Stop Python immediately.");
        }
        if stop_comsol {
            text.push_str(if *keep { " Keep the solved steps." } else { " Stop immediately and keep nothing." });
        }
    }
    if !undoable.is_empty() && undoable.len() < changed.len() {
        text.push_str(" Undo applies only to jobs that were waiting.");
    }
    let mut data = json!({"jobs":changed});
    if let Action::Move { priority: Some(priority), .. } = &request.action {
        data["priority"] = json!(priority);
        data["place"] = json!(reordered.position);
    }
    let undo = if request.context.dry_run {
        text = format!("Preview. {text} Nothing has changed.");
        engine::preview(&tx, state, inputs, &mut data, &mut text, &changed)?;
        None
    } else {
        let before = (!undoable.is_empty())
            .then(|| json!({"rows":undoable, "shifted":reordered.shifted, "removed":!removed.is_empty()}));
        let event = history::record(&tx, by, KIND, &text, before.as_ref())?;
        tx.execute(
            "INSERT INTO event_job (event_id,job_id) SELECT ?,value FROM json_each(?)",
            params![event, serde_json::to_string(&changed)?],
        )?;
        tx.commit()?;
        before.map(|_| event)
    };
    Ok(Report { message: text, data, code: 0, undo })
}

pub fn undo(tx: &Transaction, before: &Value) -> Result<String> {
    let rows: Vec<(Row, Row)> = serde_json::from_value(before["rows"].clone())?;
    let shifted: Vec<(String, i64, i64)> = serde_json::from_value(before["shifted"].clone())?;
    let mut ids = vec![];
    for (old, expected) in rows {
        let current = Row::read(tx, &old.id)?;
        if current != expected {
            return Err(format!("{} has started or changed since then.", old.id).into());
        }
        if current.end.is_some() {
            messages::withdraw(tx, &old.id)?;
        }
        old.save(tx)?;
        ids.push(old.id);
    }
    for (id, old, new) in shifted {
        tx.prepare_cached("UPDATE job SET place=? WHERE id=? AND ended_at IS NULL AND place=?")?
            .execute(params![old, id, new])?;
    }
    messages::reconsider(tx, &ids)?;
    Ok(format!("Restored {}.", ids.join(", ")))
}
