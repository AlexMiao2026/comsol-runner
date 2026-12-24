//! Keep source timestamps. A refresh between two measurements must not repeat a reading.

use crate::shared::Result;
use comsolq_shared::{
    State,
    settings::{Pressure, Ram, Sample},
};
use rusqlite::{Connection, params};
use std::time::Duration;

const MINUTE: i64 = 60_000;
const RETENTION: i64 = 25 * 60 * MINUTE;
const BATCH: i64 = 30_000;
const LEVELS: [Pressure; 4] = [Pressure::Normal, Pressure::Hold, Pressure::Freeze, Pressure::Stop];

pub(super) struct Recorder {
    pending: Vec<(String, Ram)>,
    next_save: i64,
}

impl Recorder {
    pub fn load(db: &Connection, state: &mut State, now: i64) -> Result<Self> {
        let mut query = db.prepare(
            "SELECT machine_id,at_ms,used_mb,total_mb,pressure FROM memory_sample
             WHERE at_ms BETWEEN ? AND ? ORDER BY at_ms",
        )?;
        let mut rows = query.query([now - RETENTION, now])?;
        while let Some(row) = rows.next()? {
            let id: &str = row.get_ref(0)?.as_str()?;
            let level = *LEVELS.get(usize::from(row.get::<_, u8>(4)?)).ok_or("Invalid memory pressure.")?;
            let sample = (row.get(1)?, row.get(2)?, row.get(3)?, level);
            match state.memory_history.get_mut(id) {
                Some(samples) => samples.push(sample),
                None => {
                    state.memory_history.insert(id.into(), vec![sample]);
                }
            }
        }
        for samples in state.memory_history.values_mut() {
            compact(samples, now);
            samples.shrink_to_fit();
        }
        Ok(Self { pending: vec![], next_save: now + BATCH })
    }

    pub fn observe(&mut self, state: &mut State) {
        if !state.recording.enabled {
            return;
        }
        let interval = i64::from(state.recording.interval) * 1000;
        for machine in &state.machines {
            let Some(ram) = machine.ram.filter(|_| machine.online) else { continue };
            let series = state.memory_history.entry(machine.id.clone()).or_default();
            if series.last().is_some_and(|last| ram.at_ms - last.0 < interval) {
                continue;
            }
            series.push(ram.sample());
            self.pending.push((machine.id.clone(), ram));
        }
    }

    // With a two-second idle pulse a five-second recording would otherwise slip to six.
    pub fn delay(&self, state: &State, pulse: Duration) -> Duration {
        if !state.recording.enabled {
            return pulse;
        }
        let Some(local) = state.machines.iter().find(|m| m.address.is_none()) else { return pulse };
        let Some(last) = state.memory_history.get(&local.id).and_then(|v| v.last()) else { return pulse };
        let due = last.0 + i64::from(state.recording.interval) * 1000;
        let left = due - (state.now * 1000.).round() as i64;
        pulse.min(Duration::from_millis(left.max(1000) as u64))
    }

    pub fn save_due(&mut self, db: &mut Connection, state: &mut State, now: i64) -> Result<()> {
        if now < self.next_save {
            return Ok(());
        }
        self.next_save = now + BATCH;
        for series in state.memory_history.values_mut() {
            compact(series, now);
        }
        // Limit the retry buffer even if the disk stays full.
        self.pending.retain(|(_, ram)| ram.at_ms >= now - RETENTION);
        self.flush(db, now)
    }

    pub fn flush(&mut self, db: &mut Connection, now: i64) -> Result<()> {
        let tx = db.transaction()?;
        tx.execute("DELETE FROM memory_sample WHERE at_ms < ?", [now - RETENTION])?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO memory_sample(at_ms,machine_id,used_mb,total_mb,pressure) VALUES (?,?,?,?,?)",
            )?;
            for (id, ram) in &self.pending {
                insert.execute(params![ram.at_ms, id, ram.used_mb, ram.total_mb, ram.pressure as u8])?;
            }
        }
        tx.commit()?;
        self.pending.clear();
        Ok(())
    }
}

/// Each older interval divides the next and fits at least twice in one of 72 bars
/// at the corresponding preset (15 min, 1 h, 4 h or 24 h). This keeps continuous
/// recording visible even if the peak jumps between the start and end of a bucket.
fn compact(samples: &mut Vec<Sample>, now: i64) {
    samples.retain(|s| s.0 >= now - RETENTION);
    let bucket = |t: i64| {
        let age = now - t;
        let width = if age < 5 * MINUTE {
            1
        } else if age < 15 * MINUTE {
            5_000
        } else if age < 60 * MINUTE {
            20_000
        } else if age < 240 * MINUTE {
            100_000
        } else {
            600_000
        };
        (width, t / width)
    };
    samples.dedup_by(|next, kept| {
        if bucket(next.0) != bucket(kept.0) {
            return false;
        }
        if Ram::from(*next).severity() > Ram::from(*kept).severity() {
            *kept = *next;
        }
        true
    });
}

#[cfg(test)]
mod tests;
