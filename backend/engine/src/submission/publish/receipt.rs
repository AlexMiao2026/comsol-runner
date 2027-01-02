//! A lost reply must not allocate another experiment or run, even with --again.

use super::{Action, Batch, OptionalExtension, Report, Request, Result, Transaction, params};
use crate::submission::stage::digest;

#[cfg(test)]
mod tests;

pub(super) struct Receipt<'a> {
    root: &'a str,
    key: &'a str,
    signature: String,
}

impl<'a> Receipt<'a> {
    pub(super) fn new(request: &'a Request, batch: &'a Batch) -> Result<Option<Self>> {
        let Action::Submit(submit) = &request.action else { return Ok(None) };
        let Some(key) = submit.request_id.as_deref() else { return Ok(None) };
        if key.is_empty() || key.len() > 128 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("Give --request-id 1 to 128 bytes without spaces or control characters.".into());
        }
        // The gateway can replace script and CSV paths with a different temporary folder on every retry.
        // Use the captured originals and the expanded rows in command order instead.
        let mut options = submit.clone();
        options.files.clear();
        let csv = options.runs.take().is_some();
        let files = batch.originals.values().map(|f| (&f.name, &f.source, &f.hash)).collect::<Vec<_>>();
        let runs = batch
            .runs
            .iter()
            .map(|run| {
                let script = &batch.scripts[run.script];
                (&script.name, &run.params, &run.experiment, &run.target)
            })
            .collect::<Vec<_>>();
        let signature = digest((options, csv, files, runs))?;
        Ok(Some(Self { root: &batch.project.root, key, signature }))
    }

    pub(super) fn lookup(&self, tx: &Transaction, dry: bool) -> Result<Option<Report>> {
        let saved = tx
            .query_row(
                "SELECT signature,report FROM submission_receipt WHERE root=? AND request_id=?",
                [self.root, self.key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((signature, json)) = saved else { return Ok(None) };
        if signature != self.signature {
            return Err(format!(
                "Request {} already has different inputs or options. Choose another --request-id.",
                self.key
            )
            .into());
        }
        let mut report: Report = serde_json::from_str(&json)?;
        if dry {
            report.data["dryRun"] = true.into();
            report.message = format!("Preview. Request {} was already accepted.\n{}", self.key, report.message);
        }
        Ok(Some(report))
    }

    pub(super) fn record(&self, tx: &Transaction, report: &mut Report, dry: bool) -> Result<()> {
        report.data["requestId"] = self.key.into();
        if dry {
            report.data["dryRun"] = true.into();
        } else {
            tx.execute(
                "INSERT INTO submission_receipt(root,request_id,signature,report) VALUES (?,?,?,?)",
                params![self.root, self.key, self.signature, serde_json::to_string(report)?],
            )?;
        }
        Ok(())
    }
}
