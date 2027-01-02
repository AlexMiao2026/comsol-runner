//! Select a snapshot on the writer, check and stage it on a worker, then publish it on the writer.

use super::{AKind, MB, clean, fetch, paths, remote};
use crate::gateway::Origin;
use crate::operations;
use crate::shared::{Result, history, now};
use comsolq_shared::experiment::Experiment;
use comsolq_shared::files::Kind;
use comsolq_shared::work::{Action, Report, Request};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) struct Entry {
    pub number: i64,
    pub folder: PathBuf,
    pub kind: Kind,
    pub name: String,
    pub job: Option<String>,
    pub state: String,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub(super) fetched: bool,
}

impl Entry {
    pub fn path(&self) -> Result<PathBuf> {
        let batch = format!("J{}", self.number);
        if self.folder.file_name() != Some(batch.as_ref()) {
            return Err(format!("The job folder does not belong to {batch}.").into());
        }
        paths::relative(&self.name)?;
        if let Some(job) = &self.job
            && job != &batch
            && self.name.split_once('/').map(|(run, _)| run) != Some(job)
        {
            return Err(format!("{} does not belong to {job}.", self.name).into());
        }
        Ok(self.folder.join(self.kind.id()).join(&self.name))
    }

    fn label(&self) -> String {
        format!("J{}/{}/{}", self.number, self.kind.id(), self.name)
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) struct Run {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub experiment: Option<Experiment>,
    #[serde(default)]
    root: String,
    pub script: String,
    pub state: String,
    pub seconds: Option<f64>,
    pub params: String,
}

pub struct Source {
    selection: Selection,
    origin: Option<Origin>,
}

#[derive(PartialEq)]
struct Selection {
    time: i64,
    clean_scope: Option<Vec<u8>>,
    pub(super) files: Vec<Entry>,
    pub(super) runs: Vec<Run>,
    notes: Vec<String>,
    code: u8,
    dest: Option<fetch::Destination>,
    pub(super) dry: bool,
}

pub struct Prepared {
    source: Selection,
    remote: Option<String>,
    preview: Option<String>,
    stamps: Vec<paths::Stamp>,
    hashes: Vec<String>,
    copies: Vec<fetch::Copy>,
}

#[cfg(test)]
pub fn resolve(db: &Connection, request: &Request) -> Result<Source> {
    resolve_from(db, request, None)
}

pub fn resolve_from(db: &Connection, request: &Request, origin: Option<&Origin>) -> Result<Source> {
    Ok(Source {
        selection: snapshot(db, request, now())?,
        origin: origin.filter(|_| matches!(request.action, Action::Fetch { .. })).cloned(),
    })
}

fn snapshot(db: &Connection, request: &Request, time: i64) -> Result<Selection> {
    let ctx = &request.context;
    let mut exact = HashSet::new();
    let folders: Vec<String>;
    let all = Kind::ALL.to_vec();
    let (jobs, kinds, dest, older, unfetched) = match &request.action {
        Action::Fetch { jobs, kinds, to, replace } => {
            (jobs, kinds, Some(fetch::Destination::new(db, to, *replace)?), None, false)
        }
        Action::Clean { files: Some(paths), jobs, kinds, older_seconds, unfetched, preview } => {
            if paths.is_empty() || !jobs.is_empty() || !kinds.is_empty() || older_seconds.is_some() {
                return Err("Give only exact paths with --file, or choose jobs and kinds.".into());
            }
            if !ctx.dry_run && preview.as_deref().is_none_or(|token| token.trim().is_empty()) {
                return Err("Check these files with --dry-run first, then confirm with --preview.".into());
            }
            let mut ids = BTreeSet::new();
            for path in paths {
                ids.insert(comsolq_shared::files::file_folder(path)?);
                if !exact.insert(path.as_str()) {
                    return Err(format!("{path} was listed twice.").into());
                }
            }
            folders = ids.into_iter().map(String::from).collect();
            (&folders, &all, None, None, *unfetched)
        }
        Action::Clean { files: None, jobs, kinds, older_seconds, unfetched, .. }
            if jobs.is_empty() == older_seconds.is_some() =>
        {
            (jobs, kinds, None, *older_seconds, *unfetched)
        }
        _ => return Err("Name the jobs or give their age.".into()),
    };
    if kinds.is_empty() {
        return Err("Choose at least one kind of file.".into());
    }
    let selected = if let Some(seconds) = older {
        let cutoff = time.saturating_sub(i64::try_from(seconds)?.saturating_mul(1000));
        let ids = db
            .prepare_cached(
                "SELECT j.id FROM job j JOIN submission_source x ON j.submission_id=x.submission_id
             WHERE (? OR x.root=?) AND j.submission_id IN
             (SELECT submission_id FROM job GROUP BY submission_id HAVING count(*)=count(ended_at) AND max(ended_at)<?)
             ORDER BY j.submission_id,j.run",
            )?
            .query_map(params![ctx.any, ctx.project, cutoff], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        operations::Selection { ids, ..Default::default() }
    } else if dest.is_none() {
        operations::select_folders(db, jobs, ctx)?
    } else {
        operations::select_named(db, jobs, ctx, true)?
    };
    let exact_only = !exact.is_empty();
    let clean_scope = if let Action::Clean { files, .. } = &request.action {
        Some(serde_json::to_vec(&(&ctx.project, ctx.any, jobs, kinds, older, unfetched, files))?)
    } else {
        None
    };
    let mut result =
        Selection { time, clean_scope, files: vec![], runs: vec![], notes: vec![], code: 0, dest, dry: ctx.dry_run };
    let mut originals = HashSet::new();
    let mut run = db.prepare_cached(
        "SELECT s.id,s.folder,j.script,j.state,j.params,
          (SELECT sum(ended_at-started_at) FROM attempt WHERE job_id=j.id AND purpose='solve'),
          EXISTS(SELECT 1 FROM job WHERE submission_id=s.id AND ended_at IS NULL), x.root,
          e.project_code,e.round,e.task,e.parameter_set,e.task_key,e.parameter_key,e.machine_code
         FROM job j JOIN submission s ON j.submission_id=s.id JOIN submission_source x ON x.submission_id=s.id
         LEFT JOIN current_experiment e ON e.job_id=j.id
         WHERE j.id=? AND (? OR x.root=?)",
    )?;
    let mut records = db.prepare_cached(
        "SELECT category,path,job_id,state,bytes,sha256,fetched_at IS NOT NULL FROM file
         WHERE submission_id=? AND (job_id=? OR (? AND job_id IS NULL)) AND state IN ('ready','bad','deleted')
         ORDER BY category,path",
    )?;
    for id in selected.ids {
        let (number, folder, row, open) = run.query_row(params![id, ctx.any, ctx.project], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                PathBuf::from(r.get::<_, String>(1)?),
                Run {
                    id: id.clone(),
                    experiment: crate::experiments::from_row(r)?,
                    root: r.get(7)?,
                    script: r.get(2)?,
                    state: r.get(3)?,
                    params: r.get(4)?,
                    seconds: r.get::<_, Option<i64>>(5)?.map(crate::shared::seconds),
                },
                r.get::<_, bool>(6)?,
            ))
        })?;
        if result.dest.is_some() {
            let named = selected.named.contains(&id);
            let state = &row.state;
            let copy = match state.as_str() {
                "done" => true,
                "failed" | "stopped" => {
                    if state == "failed" || result.code == 0 {
                        result.code = if state == "failed" { 1 } else { 3 };
                    }
                    result.notes.push(format!("{id} {state}, unfinished{}.", if named { "" } else { ", left out" }));
                    named
                }
                _ => {
                    if result.code == 0 {
                        result.code = 4;
                    }
                    result.notes.push(format!("{id} is {state}, left out."));
                    false
                }
            };
            result.runs.push(row);
            if !copy {
                continue;
            }
        } else if open {
            result.notes.push(format!("{id} is in an unfinished folder, left out."));
            continue;
        } else {
            result.runs.push(row);
        }
        // Originals belong to every run. Never remove a shared input on behalf of just one run.
        let shared = result.dest.is_some() || older.is_some() || jobs.contains(&format!("J{number}"));
        let mut rows = records.query(params![number, id, shared && originals.insert(number)])?;
        while let Some(r) = rows.next()? {
            let AKind(kind) = r.get(0)?;
            if !kinds.contains(&kind) {
                continue;
            }
            let state: String = r.get(3)?;
            if state == "deleted" {
                if result.dest.is_some() {
                    result.notes.push(format!("{id}: {} was cleaned.", r.get::<_, String>(1)?));
                }
                continue;
            }
            let entry = Entry {
                number,
                folder: folder.clone(),
                kind,
                name: r.get(1)?,
                job: r.get(2)?,
                state,
                bytes: u64::try_from(r.get::<_, i64>(4)?)?,
                sha256: r.get(5)?,
                fetched: r.get(6)?,
            };
            if exact_only && !exact.remove(entry.label().as_str()) {
                continue;
            }
            if result.dest.is_none() && kind == Kind::Results && !entry.fetched {
                let label = entry.label();
                if !unfetched {
                    result.notes.push(format!("{label} was never fetched, kept."));
                    continue;
                }
                result.notes.push(format!("{label} was never fetched."));
            }
            result.files.push(entry);
        }
    }
    if let Some(missing) = exact.into_iter().next() {
        return Err(format!("{missing} is missing or in an unfinished folder. Preview again.").into());
    }
    // A skipped member still belongs in runs.csv, but has no output to annotate.
    let included: HashSet<_> = result.files.iter().filter_map(|file| file.job.as_deref()).collect();
    for run in &mut result.runs {
        if !included.contains(run.id.as_str()) {
            run.experiment = None;
        }
    }
    Ok(result)
}

pub fn prepare(source: Source) -> Result<Prepared> {
    let Source { selection: source, origin } = source;
    let mut shipment = origin.map(remote::Shipment::new).transpose()?;
    // Bind the selection and every verified file, even when the database has no saved hash.
    // Leave out the request time and dry-run flag so an unchanged preview can be confirmed.
    let mut preview = source.clean_scope.as_ref().map(Sha256::new_with_prefix);
    if let Some(digest) = &mut preview {
        serde_json::to_writer(digest, &(&source.runs, &source.notes))?;
    }
    let mut stamps = Vec::new();
    let mut hashes = Vec::new();
    let mut copies = Vec::new();
    let mut destinations = HashSet::new();
    for entry in &source.files {
        let path = entry.path()?;
        let (input, stamp) = paths::open(&path)?.ok_or_else(|| format!("{} is missing.", path.display()))?;
        let mut target = source
            .dest
            .as_ref()
            .filter(|_| shipment.is_none())
            .map(|dest| dest.copy(&fetch::Destination::name(entry, &source.runs), source.dry, &mut destinations))
            .transpose()?;
        let hash = if let Some(shipment) = &mut shipment {
            shipment.add(input, entry, &source.runs, source.dry)?
        } else {
            match target.as_mut().and_then(|copy| copy.output.as_mut()) {
                Some(file) => paths::digest(input, file)?,
                None => paths::digest(input, std::io::sink())?,
            }
        };
        if stamp.bytes != entry.bytes || entry.sha256.as_ref().is_some_and(|expected| expected != &hash) {
            return Err(format!("{} differs from the job record.", path.display()).into());
        }
        if let Some(digest) = &mut preview {
            serde_json::to_writer(digest, &(entry, stamp, &hash))?;
        }
        if let Some(mut target) = target {
            target.compare(&hash)?;
            copies.push(target);
        }
        if source.dest.is_none() {
            hashes.push(hash);
        }
        stamps.push(stamp);
    }
    if shipment.is_none()
        && let Some(dest) = &source.dest
    {
        copies.extend(dest.metadata(&source.runs, source.dry, &mut destinations)?);
    }
    let preview = preview.map(|digest| format!("{:x}", digest.finalize()));
    let remote = shipment.map(|s| s.send(&source.runs, source.dry)).transpose()?;
    Ok(Prepared { source, preview, stamps, hashes, copies, remote })
}

pub fn commit(db: &mut Connection, by: history::By, request: &Request, prepared: Prepared) -> Result<Report> {
    let Prepared { source, preview, stamps, hashes, copies, remote } = prepared;
    if let Action::Clean { preview: Some(expected), .. } = &request.action
        && preview.as_ref() != Some(expected)
    {
        return Err("The files or selection changed. Preview again before deleting.".into());
    }
    if source.dest.is_none() && !source.dry {
        clean::recover(db)?;
    }
    let tx = db.transaction()?;
    if snapshot(&tx, request, source.time)? != source {
        return Err("The selection changed. Try the command again.".into());
    }
    for (file, stamp) in source.files.iter().zip(&stamps) {
        paths::check(&file.path()?, Some(*stamp))?;
    }
    let fetch = source.dest.is_some();
    let names: Vec<_> = source.files.iter().map(Entry::label).collect();
    let bytes: u64 = source.files.iter().map(|f| f.bytes).sum();
    let verb = match (fetch, source.dry) {
        (true, true) => "Would fetch",
        (false, true) => "Would delete",
        (true, false) => "Fetched",
        (false, false) => "Deleted",
    };
    let mut lines = vec![format!("{verb} {} files, {:.2} MB.", names.len(), bytes as f64 / MB)];
    if let Some(folder) = remote {
        lines.push(format!("Destination: {folder}"));
    } else if let Some(dest) = &source.dest {
        lines.push(format!("Destination: {}", dest.folder.display()));
    }
    let mut experiments = std::collections::BTreeMap::new();
    for run in &source.runs {
        if let Some(experiment) = &run.experiment {
            lines.push(format!("{} ({})", experiment.display_id, run.id));
            experiments.insert(&run.id, experiment);
        }
    }
    lines.extend(source.notes.iter().cloned());
    lines.extend(names.iter().cloned());
    let mut message = lines.join("\n");
    if let Some((end, _)) = message.char_indices().nth(9800) {
        message.truncate(end);
        message.push_str("\nRepeat with --json for the full list.");
    }
    let mut report = Report {
        message,
        data: json!({"files":names, "bytes":bytes,"notes":source.notes,"dryRun":source.dry}),
        code: source.code,
        undo: None,
    };
    if !experiments.is_empty() {
        report.data["experiments"] = serde_json::to_value(experiments)?;
    }
    if source.dry
        && let Some(token) = preview
    {
        report.message.push_str(&format!("\nConfirm this selection with --preview {token}"));
        report.data["preview"] = token.into();
    }
    if source.dry || (source.files.is_empty() && copies.is_empty()) {
        return Ok(report);
    }
    let mut changes = paths::Restored::default();
    let kind = if fetch { "fetched" } else { clean::KIND };
    let event = history::record(&tx, by, kind, &report.message, None)?;
    for run in &source.runs {
        tx.prepare_cached("INSERT INTO event_job VALUES (?,?)")?.execute(params![event, run.id])?;
    }
    if fetch {
        fetch::publish(&tx, &source.files, &copies, &mut changes)?;
    } else {
        clean::delete(&tx, by, event, &source.files, &stamps, &hashes, &mut changes)?;
        report.undo = Some(event);
        report.message.push_str("\nUndo is available for 10 minutes.");
    }
    tx.commit()?;
    changes.commit();
    Ok(report)
}
