use crate::shared::Result;
use comsolq_shared::State;
use comsolq_shared::python::PythonJob;
use comsolq_shared::queue::{Fixed, Gpu};
use comsolq_shared::work::{Changes, Choice, Context};
use rusqlite::{Connection, params};
use std::collections::HashSet;

/// Keep command order and run order. Both the old and the new number name a replacement.
pub fn select(db: &Connection, jobs: &[String], context: &Context, changing: bool) -> Result<Vec<String>> {
    Ok(select_named(db, jobs, context, changing)?.ids)
}

/// Only inspection accepts an experiment. Keep repeats, including jobs that have been superseded.
pub(super) fn inspect(db: &Connection, names: &[String]) -> Result<Vec<String>> {
    let internal = |name: &String| comsolq_shared::work::valid_job_id(name);
    if names.iter().all(internal) {
        return Ok(expand(db, names, None, Replacements::LegacyOnly)?.ids);
    }
    let mut seen = HashSet::new();
    let mut jobs = Vec::new();
    for name in names {
        let ids = if internal(name) {
            expand(db, std::slice::from_ref(name), None, Replacements::LegacyOnly)?.ids
        } else {
            experiment_ids(db, name)?
        };
        if ids.is_empty() {
            return Err(format!("No jobs match {name}.").into());
        }
        jobs.extend(ids.into_iter().filter(|id| seen.insert(id.clone())));
    }
    Ok(jobs)
}

pub(super) fn experiment_ids(db: &Connection, selector: &str) -> Result<Vec<String>> {
    let fields = comsolq_shared::experiment::selector(selector)
        .ok_or_else(|| format!("Invalid experiment selector {selector}."))?;
    let mut query = db.prepare_cached(
        "SELECT * FROM current_experiment
         WHERE project_code=?1 AND (?2 IS NULL OR round=?2) AND (?3 IS NULL OR task=?3)
           AND (?4 IS NULL OR parameter_set=?4) AND (?5 IS NULL OR machine_code=?5)
         ORDER BY submission_id,length(job_id),job_id",
    )?;
    let values = params![
        fields.project.to_ascii_uppercase(),
        fields.round,
        fields.task,
        fields.set,
        fields.machine.map(str::to_ascii_uppercase)
    ];
    let mut jobs = query
        .query_map(values, |row| Ok((crate::experiments::from_row(row)?, row.get("job_id")?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    jobs.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(jobs.into_iter().map(|(_, id)| id).collect())
}

#[derive(Default)]
pub struct Selection {
    pub ids: Vec<String>,
    /// Runs requested individually, including those named by a predecessor's number.
    pub named: HashSet<String>,
}

pub fn select_named(db: &Connection, jobs: &[String], context: &Context, changing: bool) -> Result<Selection> {
    expand(db, jobs, (changing && !context.any).then_some(context.project.as_str()), Replacements::Follow)
}

/// A stop or rerun must never target a replacement that the caller did not choose.
pub fn select_current(db: &Connection, jobs: &[String], context: &Context) -> Result<Vec<String>> {
    Ok(expand(db, jobs, (!context.any).then_some(context.project.as_str()), Replacements::Reject)?.ids)
}

/// Files stay in their original folders even when a run is replaced.
pub fn select_folders(db: &Connection, jobs: &[String], context: &Context) -> Result<Selection> {
    expand(db, jobs, (!context.any).then_some(context.project.as_str()), Replacements::Ignore)
}

pub(crate) fn members(db: &Connection, label: &str) -> Result<Vec<String>> {
    Ok(expand(db, &[label.to_owned()], None, Replacements::Follow)?.ids)
}

enum Replacements {
    Follow,
    /// A numbered job remains inspectable by its own ID after an explicit rerun.
    LegacyOnly,
    Reject,
    Ignore,
}

fn expand(db: &Connection, jobs: &[String], owner: Option<&str>, replacements: Replacements) -> Result<Selection> {
    if jobs.is_empty() {
        return Err("Name at least one job.".into());
    }
    let mut query = db.prepare_cached(
        "WITH RECURSIVE runs(run, id, owned, original, follow) AS (
           SELECT j.run, j.id, x.root IS ?3, j.id, ?4 AND (NOT ?5 OR j.experiment_id IS NULL) FROM job j
           LEFT JOIN submission_source x ON x.submission_id = j.submission_id
           WHERE j.submission_id = ?1 AND (?2 IS NULL OR j.id = ?2)
           UNION ALL
           SELECT r.run, j.id, r.owned AND x.root IS ?3, r.original, r.follow FROM runs r
           JOIN job j ON r.follow AND j.again_of = r.id
           LEFT JOIN submission_source x ON x.submission_id = j.submission_id
         )
         SELECT id, owned, run, original FROM runs
         WHERE NOT follow OR NOT EXISTS (SELECT 1 FROM job WHERE again_of = runs.id)
         ORDER BY run",
    )?;
    let mut seen = HashSet::new();
    let mut selected = Selection::default();
    for job in jobs {
        let (batch, run) = job.split_once('.').map_or((job.as_str(), None), |(id, _)| (id, Some(job)));
        let number = batch
            .strip_prefix('J')
            .and_then(|n| n.parse::<i64>().ok())
            .filter(|n| *n > 0 && format!("J{n}") == batch)
            .ok_or_else(|| format!("Invalid job number {job}."))?;
        let mut rows = query.query(params![
            number,
            run,
            owner,
            !matches!(replacements, Replacements::Ignore),
            matches!(replacements, Replacements::LegacyOnly)
        ])?;
        let mut found = false;
        while let Some(row) = rows.next()? {
            found = true;
            if owner.is_some() && !row.get::<_, bool>(1)? {
                return Err(format!("{job} belongs to another project. Use --any to change it.").into());
            }
            let id: String = row.get(0)?;
            if matches!(replacements, Replacements::Reject) {
                let original: String = row.get(3)?;
                if id != original {
                    return Err(format!("{original} was replaced by {id}. Choose {id} explicitly.").into());
                }
            }
            if run.is_some() || row.get::<_, i64>(2)? == 0 {
                selected.named.insert(id.clone());
            }
            if seen.insert(id.clone()) {
                selected.ids.push(id);
            }
        }
        if !found {
            return Err(format!("There is no job {job}.").into());
        }
    }
    Ok(selected)
}

pub fn resolve(db: &Connection, name: &str) -> Result<String> {
    let mut query = db.prepare_cached("SELECT id, name FROM machine WHERE removed_at IS NULL ORDER BY name")?;
    let mut rows = query.query([])?;
    let mut matches = Vec::new();
    let prefix = name.to_lowercase();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let label: String = row.get(1)?;
        if id == name || label.to_lowercase() == prefix {
            return Ok(id);
        }
        if !prefix.is_empty() && label.to_lowercase().starts_with(&prefix) {
            matches.push(id);
        }
    }
    match matches.len() {
        0 => Err(format!("There is no computer named {name}. See comsolq machine.").into()),
        1 => Ok(matches.remove(0)),
        _ => Err(format!("More than one computer starts with {name}. Give its full name.").into()),
    }
}

fn merge<T: Clone>(change: &Option<Choice<T>>, current: &Option<T>) -> Option<T> {
    match change {
        Some(Choice::Auto) => None,
        Some(Choice::Fixed(value)) => Some(value.clone()),
        None => current.clone(),
    }
}

pub fn choices(db: &Connection, change: &Changes, current: &Fixed, gpu_able: bool) -> Result<Fixed> {
    choices_for(db, change, current, gpu_able, MachineMatch::NameOrId)
}

pub(super) enum MachineMatch {
    NameOrId,
    ExactId,
}

/// Check all choices on the same computer. It may be offline or paused temporarily.
pub(super) fn choices_for(
    db: &Connection,
    change: &Changes,
    current: &Fixed,
    gpu_able: bool,
    matching: MachineMatch,
) -> Result<Fixed> {
    let machine = match &change.machine {
        Some(Choice::Fixed(name)) => Some(match matching {
            MachineMatch::NameOrId => resolve(db, name)?,
            // A computer removed since the editor opened must not redirect the job to a similar name.
            MachineMatch::ExactId => name.clone(),
        }),
        Some(Choice::Auto) => None,
        None => current.machine.clone(),
    };
    let cores = merge(&change.cores, &current.cores);
    let memory = merge(&change.memory, &current.memory);
    let gpu = merge(&change.gpu, &current.gpu);
    let needs_gpu = gpu == Some(Gpu::On);
    if needs_gpu && !gpu_able {
        return Err("This job cannot use the GPU. Use --gpu auto or --gpu off.".into());
    }
    if cores == Some(0) || memory == Some(0) {
        return Err("Cores and memory must be positive.".into());
    }
    let fixed = Fixed { machine, cores, memory, gpu };
    if !fits(db, &fixed, |_| true)? {
        if let Some(Choice::Fixed(id)) = &change.machine
            && matches!(matching, MachineMatch::ExactId)
            && !db.prepare_cached("SELECT 1 FROM machine WHERE id=? AND removed_at IS NULL")?.exists([id])?
        {
            return Err(format!(
                "Computer ID {id} is unavailable. No jobs changed. Review the computers and try again."
            )
            .into());
        }
        return Err("No matching computer allows these cores, memory and GPU. See comsolq machine.".into());
    }
    Ok(fixed)
}

fn fits(db: &Connection, fixed: &Fixed, mut accepts: impl FnMut(&str) -> bool) -> Result<bool> {
    let mut query = db.prepare_cached(
        "SELECT id FROM machine WHERE removed_at IS NULL AND (?1 IS NULL OR id = ?1)
           AND (?2 IS NULL OR core_limit >= ?2)
           AND (?3 IS NULL OR round(memory_limit_mb / 1024.0) >= ?3)
           AND (NOT ?4 OR (gpu_allowed AND gpu_name IS NOT NULL))",
    )?;
    let mut rows = query.query(params![fixed.machine, fixed.cores, fixed.memory, fixed.gpu == Some(Gpu::On)])?;
    while let Some(row) = rows.next()? {
        if accepts(row.get_ref(0)?.as_str()?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A job may wait for an online computer's first report. An empty report is
/// conclusive. Only computers that allow the requested resources can qualify.
pub(crate) fn python_target(db: &Connection, job: &PythonJob, fixed: &Fixed, state: &State) -> Result<()> {
    let mut failures = Vec::new();
    let allowed = fits(db, fixed, |id| {
        let Some(environments) = state.python_environments.get(id) else {
            if state.machines.iter().any(|m| m.id == id && m.online) {
                return true;
            }
            failures.push(format!("{id}: No current Python environment report."));
            return false;
        };
        match job.check_on(environments) {
            Ok(()) => true,
            Err(error) => {
                failures.push(format!("{id}: {error}"));
                false
            }
        }
    })?;
    if allowed {
        return Ok(());
    }
    if failures.is_empty() {
        return Err("No computer matches the requested Python resources.".into());
    }
    Err(failures.join("\n").into())
}
