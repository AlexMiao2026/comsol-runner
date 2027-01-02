//! Keep command order. The final --each varies fastest within a CSV row.

use crate::operations;
use crate::shared::Result;
use comsolq_shared::{
    experiment::ExperimentSpec,
    python::{PythonJob, is_script},
    queue::Param,
    work::{Context, Submit},
};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// A tiny command can otherwise allocate an unbounded cartesian product.
const MAX_RUNS: usize = 10_000;

#[derive(PartialEq)]
pub struct Project {
    pub root: String,
    name: Option<String>,
}

impl Project {
    pub fn new(context: &Context, name: Option<&str>) -> Result<Self> {
        if let Some(name) = name {
            crate::experiments::validate_project_name(name)?;
        }
        Ok(Self { root: context.project.clone(), name: name.map(|s| s.trim().to_owned()) })
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or_else(|| self.folder_name())
    }

    pub fn identity(&self) -> serde_json::Value {
        // Keep existing setup fingerprints when the folder is the project name, including on reruns.
        match &self.name {
            Some(name) if name != self.folder_name() => serde_json::json!([self.root, name]),
            _ => serde_json::json!(self.root),
        }
    }

    fn folder_name(&self) -> &str {
        if let Some((_, path)) = self.root.strip_prefix("helper:").and_then(|s| s.split_once(':')) {
            path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(path)
        } else {
            Path::new(&self.root).file_name().and_then(|s| s.to_str()).unwrap_or(&self.root)
        }
    }
}

pub struct Saved {
    pub source: PathBuf,
    pub path: PathBuf,
    pub hash: String,
    pub cleaned: bool,
}

pub struct Item {
    pub experiment: Option<ExperimentSpec>,
    pub target: Option<String>,
    pub file: PathBuf,
    pub python: Option<Arc<PythonJob>>,
    pub params: Vec<Param>,
    pub study: Option<String>,
    pub previous: Option<String>,
    pub originals: Option<Arc<BTreeMap<String, Saved>>>,
    pub keep: bool,
}

pub fn previous(db: &Connection, jobs: &[String], context: &Context) -> Result<(Project, Vec<Item>)> {
    let mut folders = BTreeMap::new();
    let mut items = Vec::new();
    let mut project = None;
    for job in operations::select_current(db, jobs, context)? {
        let (number, folder, script, study, values, keep, root, name, python) = db.query_row(
            "SELECT j.submission_id, folder, script, study, params, keep_model, x.root, s.project, j.python
             FROM job j JOIN submission s ON s.id = j.submission_id
             LEFT JOIN submission_source x ON x.submission_id=s.id WHERE j.id = ?",
            [&job],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get(3)?,
                    row.get::<_, String>(4)?,
                    row.get(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get(7)?,
                    row.get::<_, Option<String>>(8)?,
                ))
            },
        )?;
        let root = root.ok_or_else(|| format!("{job} has no saved project folder."))?;
        let saved = Project { root, name: Some(name) };
        if project.as_ref().is_some_and(|first| first != &saved) {
            return Err("Run jobs from different projects again separately.".into());
        }
        project = Some(saved);
        let originals = match folders.entry(number) {
            std::collections::btree_map::Entry::Occupied(entry) => Arc::clone(entry.get()),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut query = db.prepare_cached(
                    "SELECT path, source, sha256, state FROM file WHERE submission_id = ? AND category = 'original'",
                )?;
                let files = query
                    .query_map([number], |row| {
                        let name: String = row.get(0)?;
                        let source = PathBuf::from(row.get::<_, String>(1)?);
                        let cleaned = row.get::<_, String>(3)? == "deleted";
                        let path = Path::new(&folder).join("original").join(&name);
                        Ok((name, Saved { source, path, hash: row.get(2)?, cleaned }))
                    })?
                    .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
                Arc::clone(entry.insert(Arc::new(files)))
            }
        };
        let file = originals.get(&script).ok_or_else(|| format!("{job} has no saved {script}."))?.path.clone();
        let values: serde_json::Map<_, _> = serde_json::from_str(&values)?;
        let params = values
            .into_iter()
            .map(|(key, value)| Ok((key, value.as_str().ok_or("A saved parameter is not text.")?.to_owned())))
            .collect::<Result<_>>()?;
        let python = python.as_deref().map(serde_json::from_str).transpose()?.map(Arc::new);
        if python.is_some() != is_script(&file) {
            return Err(format!("{job} has inconsistent Python settings.").into());
        }
        items.push(Item {
            file,
            python,
            study,
            params,
            keep,
            previous: Some(job),
            originals: Some(originals),
            experiment: None,
            target: None,
        });
    }
    Ok((project.ok_or("Choose a job to run again.")?, items))
}

fn add(row: &mut Vec<Param>, name: &str, value: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('-')
        || name.contains(['=', ','])
        || name.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || value.trim().is_empty()
        || value.contains(['\0', '\r', '\n'])
    {
        return Err(format!("Check the parameter {name}={value}.").into());
    }
    if name == "gpu" {
        return Err("Use --gpu on or --gpu off to choose the GPU.".into());
    }
    if row.iter().any(|(key, _)| key == name) {
        return Err(format!("Parameter {name} was given twice.").into());
    }
    row.push((name.into(), value.into()));
    Ok(())
}

pub fn expand(submit: &Submit) -> Result<Vec<Item>> {
    if submit.files.is_empty() {
        return Err("Name a Python or Java script or a model file.".into());
    }
    let python = submit.python_options()?.map(Arc::new);
    let mut fixed = Vec::new();
    for (key, value) in &submit.params {
        add(&mut fixed, key, value)?;
    }
    let mut experiment = submit.experiment.as_deref().cloned();
    let machines = experiment.as_mut().map(|e| std::mem::take(&mut e.machines)).unwrap_or_default();
    if !machines.is_empty() && submit.change.machine.is_some() {
        return Err("Choose --machine or --machines, not both.".into());
    }
    let limit = MAX_RUNS / submit.files.len() / machines.len().max(1);
    let too_many = || format!("Submit at most {MAX_RUNS} runs at a time.");
    let mut rows = Vec::new();
    if let Some(file) = &submit.runs {
        if !Path::new(file).is_absolute() {
            return Err("Give the full path of the CSV file.".into());
        }
        let mut reader = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_path(file)
            .map_err(|e| format!("Cannot read {file}. {e}"))?;
        let header = reader.headers()?.clone();
        for record in reader.records() {
            if rows.len() >= limit {
                return Err(too_many().into());
            }
            let mut row = fixed.clone();
            let mut spec = experiment.clone();
            for (key, value) in header.iter().zip(record?.iter()) {
                if let Some(spec) = spec.as_mut()
                    && matches!(key, "task_key" | "set_key")
                {
                    let field = if key == "task_key" { &mut spec.task_key } else { &mut spec.parameter_key };
                    if value.is_empty() || field.replace(value.to_owned()).is_some() {
                        return Err(format!("Give {key} once per row, with a nonempty value.").into());
                    }
                } else {
                    add(&mut row, key, value)?;
                }
            }
            rows.push((row, spec));
        }
        if rows.is_empty() {
            return Err("The CSV needs column names and at least one run.".into());
        }
    } else {
        rows.push((fixed, experiment));
    }
    for (key, values) in &submit.each {
        if values.is_empty() {
            return Err(format!("Give at least one value for {key}.").into());
        }
        if rows.len() > limit / values.len() {
            return Err(too_many().into());
        }
        let mut next = Vec::new();
        for (base, spec) in rows {
            for value in values {
                let mut row = base.clone();
                add(&mut row, key, value)?;
                next.push((row, spec.clone()));
            }
        }
        rows = next;
    }
    if rows.len() > limit {
        return Err(too_many().into());
    }
    let mut items = Vec::new();
    for file in &submit.files {
        for (params, spec) in &rows {
            let mut experiment = spec.clone();
            if let Some(spec) = &mut experiment {
                if submit.files.len() > 1 && spec.task.is_none() && spec.task_key.is_none() {
                    spec.task_key = Some(super::stage::leaf(Path::new(file))?.to_owned());
                }
                if (submit.runs.is_some() || !submit.each.is_empty())
                    && spec.parameter_set.is_none()
                    && spec.parameter_key.is_none()
                {
                    // A reordered sweep must find the same sets, including when sent from another host.
                    let sorted = params.iter().map(|(k, v)| (k, v)).collect::<BTreeMap<_, _>>();
                    spec.parameter_key = Some(serde_json::to_string(&sorted)?);
                }
            }
            let item = |target| Item {
                file: file.into(),
                python: python.clone(),
                study: submit.study.clone(),
                params: params.clone(),
                experiment: experiment.clone(),
                target,
                previous: None,
                originals: None,
                keep: submit.change.keep_model.unwrap_or(false),
            };
            if machines.is_empty() {
                items.push(item(None));
            } else {
                items.extend(machines.iter().map(|machine| item(Some(machine.clone()))));
            }
        }
    }
    Ok(items)
}

pub fn single(file: &str, params: &[Param], study: Option<String>) -> Result<Item> {
    if is_script(file) {
        return Err("Python jobs have no mesh to measure.".into());
    }
    let mut row = Vec::new();
    for (key, value) in params {
        add(&mut row, key, value)?;
    }
    Ok(Item {
        file: file.into(),
        python: None,
        params: row,
        study,
        previous: None,
        originals: None,
        keep: false,
        experiment: None,
        target: None,
    })
}
