//! Starts are consumed here only, never in a preview or while loading a page.

use super::{Engine, Pool};
use crate::execution::{Change, Notice, manifest};
use crate::shared::Result;

impl Engine {
    pub(super) fn dispatch(&mut self, pool: &Pool) -> Result<()> {
        self.workers.reattach(&self.db, pool.receiver())?;
        let mut manifest_changed = self.changed.jobs || self.changed.folders;
        let notify = self.changed.any();
        self.refresh()?;
        if super::planning::oversized(&mut self.db, &self.state, &self.inputs)? {
            self.changed.jobs = true;
            self.changed.folders = true;
            manifest_changed = true;
            self.refresh()?;
        }
        if self.workers.protect(&mut self.db, &self.state, &self.inputs)? {
            self.changed.jobs = true;
            self.refresh()?;
        }
        self.measure_waiting(pool)?;
        let decisions = std::mem::take(&mut self.decisions);
        for handover in decisions.preemptions {
            self.changed.jobs |= self.workers.preempt(&mut self.db, &handover.cutoff, &handover.victims)?;
        }
        self.workers.caps(&self.state, &decisions.starts);
        if decisions.starts.iter().any(|s| s.gpu && self.state.machine(&s.machine).is_some_and(|m| m.address.is_none()))
        {
            self.computer.refresh_gpu();
            self.workers.gpu_now = self.computer.gpu_used_mb;
        }
        for start in decisions.starts {
            self.changed.jobs |=
                self.workers.start(&mut self.db, &self.state, &self.inputs, &start, pool.receiver())?;
        }
        let manifest_changed = manifest_changed || self.changed.jobs;
        // A start may be followed immediately by a worker update, even with
        // no connected watcher. Publish it before taking the next order.
        if self.changed.jobs && self.watchers.is_empty() {
            self.refresh()?;
        }
        if notify {
            self.tell()?;
        } else {
            self.tell_changes()?;
        }
        if manifest_changed {
            self.save_manifest(pool)?;
        }
        self.workers.acknowledge(&self.db)
    }

    pub(super) fn save_manifest(&mut self, pool: &Pool) -> Result<()> {
        if !self.saving
            && let Some(snapshot) = manifest::next(&self.db)?
        {
            pool.write(snapshot)?;
            self.saving = true;
        }
        Ok(())
    }

    pub(super) fn observe(&mut self, notice: Notice) -> Result<()> {
        let change = match self.workers.update(&mut self.db, &notice) {
            Ok(change) => change,
            Err(e) => {
                // The remote reader waits here until the record and its sequence commit together.
                if notice.needs_retry() {
                    self.pending.push(notice);
                }
                return Err(e);
            }
        };
        match change {
            Change::None => {}
            Change::Usage => self.changed.usage = true,
            Change::Ended => {
                self.changed.machines = true;
                self.changed.jobs = true;
                self.changed.folders = true;
            }
            Change::Stage => self.changed.jobs = true,
            Change::Progress { id, done, total, percent } => {
                self.changed.usage = true;
                if let Some(job) = self.state.jobs.iter_mut().find(|job| job.id == id) {
                    let next =
                        (job.step.done.max(done), total.or(job.step.total), job.percent.max(percent.unwrap_or(0)));
                    if next != (job.step.done, job.step.total, job.percent) {
                        (job.step.done, job.step.total, job.percent) = next;
                        job.end = None;
                    }
                }
            }
        }
        Ok(())
    }
}
