//! Each reader waits for the last committed sequence in a bounded group.

use super::{Link, Notice};
use crate::shared::Result;
use comsolq_engine::runs::worker::remote::{Record, ack};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct Cursor {
    pub group: String,
    pub sequence: u64,
    pub saved: Option<Sender<()>>,
}

pub(super) fn ingest(attempt: i64, group: &str, record: Record, flush: bool, post: impl Fn(Notice) -> bool) -> bool {
    let (saved, reply) = flush.then(mpsc::channel).unzip();
    let cursor = Cursor { group: group.into(), sequence: record.sequence, saved };
    post(Notice { attempt, cursor: Some(cursor), observed_at: record.at_ms, update: record.update })
        && reply.is_none_or(|rx| rx.recv().is_ok())
}

pub(super) enum Advance {
    Stale,
    Repeated,
    Next,
}

impl Cursor {
    pub fn confirm(&self) {
        if let Some(saved) = &self.saved {
            let _ = saved.send(());
        }
    }

    pub fn advance(&self, tx: &Transaction, attempt: i64) -> Result<Advance> {
        let heard: Option<i64> = tx
            .query_row(
                "SELECT a.heard FROM attempt a JOIN run_control c ON c.attempt_id=a.id
             WHERE a.id=? AND c.group_name=? AND a.ended_at IS NULL",
                params![attempt, self.group],
                |r| r.get(0),
            )
            .optional()?;
        let Some(heard) = heard else { return Ok(Advance::Stale) };
        let heard = u64::try_from(heard)?;
        if self.sequence <= heard {
            return Ok(Advance::Repeated);
        }
        if heard + 1 != self.sequence {
            return Err(format!("Missing event {} of attempt {attempt}.", heard + 1).into());
        }
        tx.execute("UPDATE attempt SET heard=? WHERE id=?", params![i64::try_from(self.sequence)?, attempt])?;
        Ok(Advance::Next)
    }
}

/// The run_control row of an ended attempt is the durable receipt queue.
/// There is at most one outstanding cleanup RPC per helper.
#[derive(Default)]
pub(super) struct Receipts {
    pub reload: bool,
    outstanding: HashMap<i64, Receipt>,
}

struct Receipt {
    machine: String,
    group: String,
    sequence: u64,
    reply: Option<Receiver<bool>>,
    next: Instant,
}

impl Receipts {
    pub fn send(&mut self, db: &Connection, links: &HashMap<String, Link>) -> Result<()> {
        let now = Instant::now();
        if self.reload {
            let mut query = db.prepare_cached(
                "SELECT c.attempt_id,a.machine_id,c.group_name,a.heard FROM run_control c
                 CROSS JOIN attempt a ON a.id=c.attempt_id
                 WHERE a.ended_at IS NOT NULL AND a.heard>0",
            )?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                self.outstanding.entry(row.get(0)?).or_insert(Receipt {
                    machine: row.get(1)?,
                    group: row.get(2)?,
                    sequence: u64::try_from(row.get::<_, i64>(3)?)?,
                    next: now,
                    reply: None,
                });
            }
            self.reload = false;
        }
        let mut busy = HashSet::new();
        let mut done = Vec::new();
        for (&attempt, item) in &mut self.outstanding {
            if let Some(reply) = &item.reply {
                match reply.try_recv() {
                    Ok(true) => {
                        db.execute(
                            "DELETE FROM run_control WHERE attempt_id=? AND group_name=?",
                            params![attempt, item.group],
                        )?;
                        done.push(attempt);
                    }
                    Err(TryRecvError::Empty) => {
                        busy.insert(item.machine.clone());
                    }
                    Err(TryRecvError::Disconnected) | Ok(false) => {
                        item.reply = None;
                        item.next = now + Duration::from_secs(5);
                    }
                }
            }
        }
        for id in done {
            self.outstanding.remove(&id);
        }
        for item in self.outstanding.values_mut() {
            if item.next > now || !busy.insert(item.machine.clone()) {
                continue;
            }
            let Some(peer) = links.get(&item.machine).and_then(Link::peer) else { continue };
            let (send, reply) = mpsc::channel();
            let group = item.group.clone();
            let sequence = item.sequence;
            thread::Builder::new().name("receipt".into()).spawn(move || {
                let _ = send.send(ack(&peer, &group, sequence).is_ok());
            })?;
            item.reply = Some(reply);
        }
        Ok(())
    }
}
