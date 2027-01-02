//! A Cutoff owns a handover only while it can still run. Bookings stay open until the worker confirms its end.

use super::{Workers, record};
use crate::shared::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

pub fn cutoff_holds(db: &Connection) -> Result<HashMap<String, String>> {
    let mut query = db.prepare_cached("SELECT job_id,cutoff_id FROM cutoff_holds")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

impl Workers {
    /// Recheck the entire selection before sending any signals. A stale plan cannot stop half a group.
    pub fn preempt(&mut self, db: &mut Connection, cutoff: &str, victims: &[String]) -> Result<bool> {
        if victims.is_empty() {
            return Ok(false);
        }
        let tx = db.transaction()?;
        let ready = tx
            .prepare_cached(
                "SELECT 1 FROM job j JOIN job_input i ON j.id=i.job_id
             WHERE j.id=?1 AND j.state='waiting' AND j.priority=0 AND j.latest=1 AND j.paused_by IS NULL
               AND NOT EXISTS (SELECT 1 FROM setting WHERE name='queue_paused_by')
               AND NOT EXISTS (SELECT 1 FROM cutoff_holds WHERE cutoff_id=?1 OR job_id=?1)
               AND NOT EXISTS (SELECT 1 FROM job old WHERE old.state IN ('running','stopping')
                               AND (old.id=j.again_of OR (old.fingerprint=j.fingerprint AND old.dedup_scope=j.dedup_scope)))",
            )?
            .exists([cutoff])?;
        if !ready {
            return Ok(false);
        }
        let mut host = None;
        let mut attempts = Vec::with_capacity(victims.len());
        for victim in victims {
            let selected = tx
                .prepare_cached(
                    "SELECT a.id,a.machine_id FROM attempt a JOIN job j ON j.id=a.job_id
                 JOIN run_control r ON r.attempt_id=a.id JOIN machine m ON m.id=a.machine_id
                 JOIN job_input i ON i.job_id=j.id AND i.force_stop=0
                 JOIN job c ON c.id=?2
                 WHERE a.job_id=?1 AND a.ended_at IS NULL AND a.purpose='solve' AND a.stage IN ('start','run')
                   AND a.cutoff_id IS NULL AND r.pressure_stop IS NULL
                   AND j.latest=1 AND j.priority<>0 AND j.state='running' AND j.paused_by IS NULL
                   AND m.removed_at IS NULL AND m.paused_by IS NULL
                   AND (c.asked_machine IS NULL OR c.asked_machine=m.id)
                   AND NOT EXISTS (SELECT 1 FROM job old JOIN attempt busy ON busy.job_id=old.id
                                   WHERE old.experiment_id=c.experiment_id AND busy.machine_id=m.id
                                   AND busy.purpose='solve' AND busy.ended_at IS NULL)
                   AND NOT EXISTS (SELECT 1 FROM timeline WHERE id=j.id AND source='Attempt '||a.number)",
                )?
                .query_row(params![victim, cutoff], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .optional()?;
            let Some((attempt, machine)) = selected else { return Ok(false) };
            let Some(active) = self.active.get(&attempt) else { return Ok(false) };
            if active.stop.is_some()
                || active.monitor.collecting
                || active.monitor.pressure_stop
                || host.as_ref().is_some_and(|id| id != &machine)
            {
                return Ok(false);
            }
            host = Some(machine);
            tx.execute("UPDATE attempt SET cutoff_id=? WHERE id=?", params![cutoff, attempt])?;
            tx.execute("UPDATE job SET state='stopping' WHERE id=?", [victim])?;
            record(&tx, victim, "cutoff", &format!("{victim} is stopping for Cutoff {cutoff}."))?;
            attempts.push(attempt);
        }
        tx.commit()?;
        for attempt in attempts {
            if let Some(active) = self.active.get_mut(&attempt) {
                active.signal(active.keep, Some(true));
            }
        }
        Ok(true)
    }
}
