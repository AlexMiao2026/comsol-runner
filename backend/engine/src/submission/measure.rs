//! A probe uses either a new snapshot or a waiting job's checked inputs.
//! A first reading is reusable only for the exact input fingerprint.

use super::{batch, stage};
use crate::shared::{Result, history};
use comsolq_engine::memory::{self, Match, Peak};
use comsolq_engine::runs::worker::size;
use comsolq_shared::{
    queue::Param,
    settings::Machine,
    work::{Action, Measure, ModelKind, Report, Request},
};
use rusqlite::{Connection, Transaction, params};
use serde_json::json;
use std::path::PathBuf;

pub fn number(kind: ModelKind, unknowns: u64) -> Result<Report> {
    let kind = match kind {
        ModelKind::Sweep => "sweep",
        ModelKind::Eigen => "eigen",
        ModelKind::Load => "load",
    };
    let standard = memory::standard(kind, unknowns).ok_or("Give a positive number of unknowns.")?;
    let estimate = memory::estimate(kind, Some(unknowns), false, &[]);
    Ok(Report {
        message: format!(
            "{unknowns} unknowns, {kind}. Compact part {:.1} GB, thin part {:.1} GB, 2D {:.1} GB. Book {} GB.",
            standard.compact, standard.thin, standard.section, estimate.gb
        ),
        data: json!({"kind":kind,"unknowns":unknowns,"compact":standard.compact,"thin":standard.thin,
                    "section":standard.section,"memory":estimate.gb,"source":estimate.source}),
        code: 0,
        undo: None,
    })
}

pub struct Probe {
    pub fingerprint: String,
    folder: PathBuf,
    compiled: PathBuf,
    class: String,
    script: String,
    kind: String,
    study: Option<String>,
    params: Vec<Param>,
    gpu: bool,
    java_io: bool,
    minimum: Option<u32>,
    _snapshot: Option<tempfile::TempDir>,
}

pub struct Reading {
    pub unknowns: u64,
    pub elements: Option<u64>,
    pub report: Report,
}

impl Probe {
    #[cfg(test)]
    pub fn check(request: &Request, machine: &Machine) -> Result<Self> {
        let mut request = request.clone();
        let intake = crate::gateway::capture_work(&mut request)?;
        Self::check_from(&request, machine, &intake)
    }

    pub fn check_from(request: &Request, machine: &Machine, intake: &crate::gateway::Intake) -> Result<Self> {
        let Action::Measure(Measure::File { file, params, study }) = &request.action else {
            return Err("Give a model to measure.".into());
        };
        let item = batch::single(file, params, study.clone())?;
        let project = batch::Project::new(&request.context, None)?;
        let batch = stage::prepare(project, machine, vec![item], intake)?;
        let script = &batch.scripts[0];
        let folder = batch.folder.path().to_owned();
        Ok(Self {
            fingerprint: batch.runs[0].fingerprint.clone(),
            compiled: folder.join("other/0"),
            folder,
            class: script.class.clone(),
            script: script.name.clone(),
            kind: script.settings.kind.clone(),
            study: script.settings.study.clone(),
            params: params.clone(),
            gpu: script.settings.gpu,
            java_io: script.settings.java_io,
            minimum: script.settings.minimum,
            _snapshot: Some(batch.folder),
        })
    }

    pub fn waiting(db: &Connection, id: &str) -> Result<Self> {
        let mut query = db.prepare_cached(
            "SELECT j.*,s.folder,i.class,i.java_io,i.min_memory_mb
             FROM job j JOIN job_input i ON i.job_id=j.id JOIN submission s ON s.id=j.submission_id
             WHERE j.id=? AND j.state='waiting' AND j.latest=1 AND j.paused_by IS NULL",
        )?;
        let mut rows = query.query([id])?;
        let r = rows.next()?.ok_or("The job is no longer waiting.")?;
        if r.get::<_, Option<String>>("python")?.is_some() {
            return Err("Python jobs have no mesh to measure.".into());
        }
        let folder = PathBuf::from(r.get::<_, String>("folder")?);
        let mut compiled = folder.join("other");
        if r.get::<_, u32>("run")? > 0 {
            compiled.push(id);
        }
        // The queue view replaces unit brackets with spaces. COMSOL needs the original values.
        let params = serde_json::from_str::<serde_json::Map<_, _>>(&r.get::<_, String>("params")?)?
            .into_iter()
            .map(|(k, v)| Ok((k, v.as_str().ok_or("Invalid parameter.")?.to_owned())))
            .collect::<Result<_>>()?;
        Ok(Self {
            fingerprint: r.get("fingerprint")?,
            folder,
            compiled,
            class: r.get("class")?,
            script: r.get("script")?,
            kind: r.get("kind")?,
            study: r.get("study")?,
            params,
            gpu: r.get("gpu_able")?,
            java_io: r.get("java_io")?,
            minimum: r.get("min_memory_mb")?,
            _snapshot: None,
        })
    }

    fn details(&self, dry: bool) -> serde_json::Value {
        json!({"file":self.script,"kind":self.kind,"study":self.study,"params":self.params,"dryRun":dry,
          "limits":{"cores":size::CORES,"memoryMb":size::MEMORY_MB,
                "timeoutSeconds":size::TIMEOUT.as_secs(),"gpu":false,"hardCap":cfg!(windows)}})
    }

    /// Check on the actor after compilation. A solve or another probe may have finished meanwhile.
    pub fn cached(&self, db: &Connection, dry: bool) -> Result<Option<Report>> {
        let mut unknowns = db
            .query_row("SELECT max(unknowns) FROM mesh WHERE fingerprint=?", [&self.fingerprint], |r| {
                r.get::<_, Option<i64>>(0)
            })?
            .map(u64::try_from)
            .transpose()?;
        let mut peaks = vec![];
        let mut query = db.prepare_cached(
            "SELECT j.unknowns, a.peak_memory_mb, a.peak_reserved_mb, a.gpu
             FROM job j JOIN attempt a ON a.job_id=j.id
             WHERE j.fingerprint=? AND j.state='done' AND a.purpose='solve' AND a.requeued_why IS NULL",
        )?;
        let mut rows = query.query([&self.fingerprint])?;
        while let Some(row) = rows.next()? {
            let size = row.get::<_, Option<i64>>(0)?.map(u64::try_from).transpose()?;
            unknowns = unknowns.max(size);
            if !row.get::<_, bool>(3)?
                && let Some(peak) = row.get::<_, Option<f64>>(1)?.filter(|n| *n > 0.)
            {
                peaks.push(Peak {
                    related: Match::Setup,
                    unknowns: size,
                    gpu: false,
                    gb: peak / 1024.,
                    reserved_gb: row.get::<_, Option<f64>>(2)?.unwrap_or(0.) / 1024.,
                    gpu_gb: 0.,
                    seconds: 0.,
                });
            }
        }
        let mut data = self.details(dry);
        if unknowns.is_some() || !peaks.is_empty() {
            data["measurement"] = json!("history");
            return Ok(Some(self.report(data, "from earlier measurements", unknowns, &peaks)));
        }
        if self.kind == "images" {
            return Err("An image export has no mesh to measure.".into());
        }
        if dry {
            data["measurement"] = json!("preview");
            return Ok(Some(Report {
                message: format!("{} would be measured on 2 cores with 4 GB for up to 10 minutes.", self.script),
                data,
                code: 0,
                undo: None,
            }));
        }
        if db.query_row(
            "SELECT EXISTS (SELECT 1 FROM job WHERE fingerprint=? AND state IN ('running','stopping'))",
            [&self.fingerprint],
            |r| r.get::<_, bool>(0),
        )? {
            return Err("The same inputs are running. Wait for that job to finish.".into());
        }
        Ok(None)
    }

    pub fn run(self, comsol: &str, control: &size::Control) -> Result<Reading> {
        let measured = size::Model {
            comsol: comsol.as_ref(),
            original: &self.folder.join("original"),
            compiled: &self.compiled,
            class: &self.class,
            script: &self.script,
            kind: &self.kind,
            study: self.study.as_deref(),
            params: &self.params,
            gpu_able: self.gpu,
            java_io: self.java_io,
        }
        .measure_until(&self.folder, control)?;
        let seconds = measured.elapsed.as_secs_f64();
        let mut data = self.details(false);
        data["measurement"] = json!("mesh");
        data["elements"] = json!(measured.elements);
        data["seconds"] = json!(seconds);
        data["solverWorkSeen"] = json!(measured.solver_work);
        let cutoff = if measured.solver_work {
            "Stopped at the first size reading. The log already showed solver work"
        } else {
            "Stopped at the first size reading"
        };
        let origin = format!("measured in {seconds:.1} s on 2 cores with 4 GB. {cutoff}");
        let report = self.report(data, &origin, Some(measured.unknowns), &[]);
        Ok(Reading { unknowns: measured.unknowns, elements: measured.elements, report })
    }

    fn report(&self, mut data: serde_json::Value, origin: &str, unknowns: Option<u64>, peaks: &[Peak]) -> Report {
        let estimate = memory::estimate(&self.kind, unknowns, false, peaks);
        let minimum = self.minimum.unwrap_or(0).div_ceil(1024);
        let gb = estimate.gb.max(minimum);
        let size = unknowns.map_or(String::new(), |n| format!("{n} unknowns. "));
        let source = if minimum > estimate.gb { "the script's minimum".into() } else { estimate.source };
        data["unknowns"] = json!(unknowns);
        data["memory"] = json!(gb);
        data["source"] = json!(source);
        Report {
            message: format!("{} {origin}. {size}Book {gb} GB ({source}).", self.script),
            data,
            code: 0,
            undo: None,
        }
    }
}

impl Reading {
    pub fn save(&self, tx: &Transaction, fingerprint: &str, by: history::By, job: Option<&str>) -> Result<()> {
        let unknowns = i64::try_from(self.unknowns)?;
        let elements = self.elements.map(i64::try_from).transpose()?;
        tx.execute("INSERT INTO mesh VALUES (?,?) ON CONFLICT(fingerprint) DO UPDATE SET unknowns=max(unknowns,excluded.unknowns)",
            params![fingerprint,unknowns])?;
        tx.execute(
            "UPDATE job SET unknowns=?,elements=? WHERE fingerprint=? AND state='waiting' AND unknowns IS NULL",
            params![unknowns, elements, fingerprint],
        )?;
        if let Some(id) = job {
            crate::execution::record(tx, id, "measured", &format!("{id} {}", self.report.message))?;
        } else {
            history::record(tx, by, "measured", &self.report.message, None)?;
        }
        Ok(())
    }
}
