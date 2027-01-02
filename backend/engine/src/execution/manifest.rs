//! SQLite is authoritative. A crash before the atomic replacement leaves a pending version.

use crate::shared::{Result, now};
use comsolq_engine::runs::worker::{check_folder, open_regular};
use comsolq_shared::experiment::Experiment;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::PathBuf;

/// Include waiting jobs removed or restored by a command, and files cleaned or restored after the run.
pub fn register(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TEMP TABLE manifest_retry(name TEXT PRIMARY KEY,after_ms INTEGER NOT NULL);
         CREATE TEMP TRIGGER submitted_manifest AFTER INSERT ON submission_source
         BEGIN
           INSERT INTO setting VALUES ('manifest:'||NEW.submission_id,hex(randomblob(16)));
         END;
         CREATE TEMP TRIGGER changed_manifest AFTER UPDATE OF state,retry_limit ON job
         WHEN (NEW.state<>OLD.state OR NEW.retry_limit<>OLD.retry_limit) AND EXISTS (SELECT 1 FROM job_input WHERE job_id=NEW.id)
         BEGIN
           INSERT INTO setting VALUES ('manifest:'||NEW.submission_id,hex(randomblob(16)))
           ON CONFLICT(name) DO UPDATE SET value=excluded.value;
         END;
         CREATE TEMP TRIGGER file_manifest AFTER UPDATE OF state ON file
         WHEN NEW.state<>OLD.state AND EXISTS (SELECT 1 FROM submission_source WHERE submission_id=NEW.submission_id)
         BEGIN
           INSERT INTO setting VALUES ('manifest:'||NEW.submission_id,hex(randomblob(16)))
           ON CONFLICT(name) DO UPDATE SET value=excluded.value;
         END;",
    )?;
    Ok(())
}

pub struct Snapshot {
    name: String,
    version: String,
    folder: PathBuf,
    data: String,
    experiments: HashMap<String, Labels>,
}

struct Labels {
    current: Experiment,
    attempts: HashMap<u32, String>,
}

pub struct Saved {
    name: String,
    version: String,
    result: io::Result<()>,
}

/// Snapshot one submission on the actor, then write and sync on the pool.
pub fn next(db: &Connection) -> Result<Option<Snapshot>> {
    let mut query = db.prepare_cached(
        "SELECT k.name,k.value,s.folder,
           json_object('id','J'||s.id,'name',s.name,'project',s.project,'submittedAt',s.submitted_at,
           'jobs',json((SELECT json_group_array(json_object(
                'id',j.id,'script',j.script,'params',json(j.params),'study',j.study,'kind',j.kind,'python',json(j.python),
                'fingerprint',j.fingerprint,'retries',j.retry_limit,'state',j.state,'endedAt',j.ended_at,'error',j.error_title,
                'attempts',json((SELECT json_group_array(json_object(
                    'number',a.number,'machine',a.machine_id,'cores',a.cores,'gpu',a.gpu,'cpuSeconds',a.cpu_seconds,
                    'memoryMB',a.memory_mb,'initialMemoryMB',a.initial_memory_mb,'commitCapMB',a.commit_cap_mb,
                    'peakMemoryMB',a.peak_memory_mb,'peakReservedMB',a.peak_reserved_mb,
                    'peakGpuMemoryMB',a.peak_gpu_memory_mb,'requestMB',a.request_mb,'requestRamMB',a.request_ram_mb,
                    'refusedMB',a.refused_mb,'frozenSeconds',a.frozen_s,'requeued',a.requeued_why,'retryError',a.retry_error,'cutoff',a.cutoff_id,
                    'startedAt',a.started_at,'endedAt',a.ended_at,'stage',a.stage,'exitCode',a.exit_code))
                    FROM attempt a WHERE a.job_id=j.id)))
                ORDER BY j.run) FROM job j WHERE j.submission_id=s.id)),
           'files',json((SELECT json_group_array(json_object(
                'job',f.job_id,'category',f.category,'path',f.path,'bytes',f.bytes,'sha256',f.sha256,
                'state',f.state,'problem',f.problem)) FROM file f WHERE f.submission_id=s.id))),
           s.id
         FROM setting k JOIN submission s ON s.id=cast(substr(k.name,10) AS INTEGER)
         WHERE k.name GLOB 'manifest:*'
         AND NOT EXISTS (SELECT 1 FROM manifest_retry WHERE name=k.name AND after_ms>?) LIMIT 1",
    )?;
    let Some((mut snapshot, submission)) = query
        .query_row([now()], |r| {
            let snapshot = Snapshot {
                name: r.get(0)?,
                version: r.get(1)?,
                folder: r.get::<_, String>(2)?.into(),
                data: r.get(3)?,
                experiments: HashMap::new(),
            };
            Ok((snapshot, r.get::<_, i64>(4)?))
        })
        .optional()?
    else {
        return Ok(None);
    };
    // Capture the whole batch in one read. Merge the labels into the JSON off the queue thread.
    let mut labels = db.prepare_cached(
        "SELECT e.*,a.number,a.machine_code AS saved_code FROM current_experiment e
         LEFT JOIN attempt a ON a.job_id=e.job_id AND a.machine_code IS NOT NULL WHERE e.submission_id=?",
    )?;
    let mut rows = labels.query([submission])?;
    while let Some(row) = rows.next()? {
        let Some(current) = crate::experiments::from_row(row)? else { continue };
        let labels = snapshot
            .experiments
            .entry(row.get("job_id")?)
            .or_insert_with(|| Labels { current, attempts: HashMap::new() });
        if let Some(number) = row.get("number")? {
            labels.attempts.insert(number, row.get("saved_code")?);
        }
    }
    Ok(Some(snapshot))
}

fn numbered_jobs(data: &str, experiments: &HashMap<String, Labels>) -> io::Result<Value> {
    let mut manifest: Value = serde_json::from_str(data)?;
    let invalid = || io::Error::other("Missing job or attempt fields in the manifest.");
    for job in manifest["jobs"].as_array_mut().ok_or_else(invalid)? {
        let id = job["id"].as_str().ok_or_else(invalid)?;
        let Some(labels) = experiments.get(id) else { continue };
        for attempt in job["attempts"].as_array_mut().ok_or_else(invalid)? {
            let number: u32 = serde_json::from_value(attempt["number"].clone())?;
            if let Some(code) = labels.attempts.get(&number) {
                let label = labels.current.clone().with_machine(Some(code.clone()));
                attempt["machineCode"] = Value::String(code.clone());
                attempt["displayId"] = Value::String(label.display_id);
            }
        }
        job["displayId"] = Value::String(labels.current.display_id.clone());
        job["experiment"] = serde_json::to_value(&labels.current)?;
    }
    Ok(manifest)
}

impl Snapshot {
    pub fn save(self) -> Saved {
        let result = self.write();
        Saved { name: self.name, version: self.version, result }
    }

    fn write(&self) -> io::Result<()> {
        check_folder(&self.folder)?;
        let target = self.folder.join("job.json");
        match open_regular(&target) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        if self.experiments.is_empty() {
            writeln!(file, "{}", self.data)?;
        } else {
            serde_json::to_writer(&mut file, &numbered_jobs(&self.data, &self.experiments)?)?;
            writeln!(file)?;
        }
        file.as_file().sync_all()?;
        file.persist(target)?;
        Ok(())
    }
}

impl Saved {
    pub fn acknowledge(self, db: &Connection) -> Result<()> {
        // One unavailable folder must not hold up every other submission.
        if let Err(e) = self.result {
            db.execute("INSERT OR REPLACE INTO manifest_retry VALUES (?,?)", params![self.name, now() + 60_000])?;
            return Err(format!("Could not write {}. {e}", self.name).into());
        }
        db.execute("DELETE FROM manifest_retry WHERE name=?", [&self.name])?;
        db.execute("DELETE FROM setting WHERE name=? AND value=?", params![self.name, self.version])?;
        Ok(())
    }
}
