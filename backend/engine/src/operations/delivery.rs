//! The engine owns all claims. Only an actual handover and a command's receipt survive a restart.

use crate::shared::{Result, now};
use comsolq_shared::connection::{self, SILENCE};
use comsolq_shared::work::{Context, Report};
use rusqlite::{Connection, params};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const INACTIVE_MS: i64 = 30 * 60 * 1000;
const SEND_TIMEOUT: Duration = Duration::from_secs(20);

struct Claim {
    context: Context,
    until: Instant,
    // A pending wait reserves only its own jobs. An empty list means the whole session.
    waiting: Option<Vec<String>>,
    way: &'static str,
    ids: Vec<i64>,
    shown_through: i64,
}

#[derive(Default)]
pub struct Delivery {
    codex: Option<PathBuf>,
    active: HashMap<String, Instant>,
    claims: HashMap<u64, Claim>,
    token: u64,
    sending: Option<i64>,
    retries: HashMap<i64, Instant>,
}

impl Delivery {
    pub fn configure(&mut self, home: &Path) {
        if cfg!(test)
            || std::env::var_os("COMSOLQ_HOME").is_some()
            || std::env::var_os("COMSOLQ_REPLAY").is_some()
            || home != connection::home()
        {
            return;
        }
        self.codex = std::env::var_os("COMSOLQ_CODEX").map(PathBuf::from).filter(|path| {
            path.is_absolute() && (!cfg!(windows) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
        });
    }

    pub fn visit(&mut self, ctx: &Context) {
        self.expire();
        if !ctx.dry_run
            && let Some(session) = &ctx.session
        {
            self.active.insert(session.clone(), Instant::now() + Duration::from_millis(INACTIVE_MS as u64));
        }
    }

    fn expire(&mut self) {
        let time = Instant::now();
        self.active.retain(|_, until| *until > time);
        self.claims.retain(|_, claim| claim.until > time);
        self.retries.retain(|_, until| *until > time);
    }

    pub(super) fn handoff(&self, session: &str) -> bool {
        agent(session) && !self.active.contains_key(session)
    }

    pub(super) fn reserved(&self, session: Option<&str>, project: &str, label: &str) -> bool {
        self.claims.values().any(|claim| {
            claim.context.session.as_deref() == session
                && claim.context.project == project
                && claim.waiting.as_ref().is_some_and(|jobs| jobs.is_empty() || jobs.iter().any(|j| j == label))
        })
    }

    pub(super) fn taken(&self, id: i64) -> bool {
        self.claims.values().any(|claim| claim.ids.contains(&id))
    }

    pub(super) fn claim(
        &mut self,
        ctx: &Context,
        jobs: Option<&[String]>,
        pending: bool,
        way: &'static str,
        ids: Vec<i64>,
        report: &mut Report,
    ) {
        if ctx.dry_run {
            return;
        }
        if let Some(jobs) = jobs {
            self.claims.retain(|_, claim| claim.context != *ctx || claim.waiting.as_deref() != Some(jobs));
        }
        if ids.is_empty() && !pending {
            return;
        }
        self.token = (self.token + 1).max(now() as u64);
        let waiting = jobs.filter(|_| pending).map(<[String]>::to_vec);
        let until = Instant::now() + SILENCE * 2;
        let shown_through = shown_through(report);
        self.claims.insert(self.token, Claim { context: ctx.clone(), until, waiting, way, ids, shown_through });
        report.data["receipt"] = json!(self.token);
    }

    pub fn receipt(&mut self, db: &mut Connection, ctx: &Context, token: u64, json: bool) -> Result<Report> {
        if let Some(claim) = self.claims.get(&token)
            && claim.context == *ctx
            && !ctx.dry_run
        {
            let tx = db.transaction()?;
            for id in &claim.ids {
                if json || *id <= claim.shown_through {
                    acknowledge(&tx, *id, claim.way)?;
                }
            }
            tx.commit()?;
            self.claims.remove(&token);
        }
        Ok(Report { message: String::new(), data: json!({}), code: 0, undo: None })
    }

    /// Never put the script, command line, user note or solver text into a conversation.
    pub fn next(&mut self, db: &Connection) -> Result<Option<Wake>> {
        self.expire();
        let Some(program) = &self.codex else { return Ok(None) };
        if self.sending.is_some() {
            return Ok(None);
        }
        let mut query = db.prepare_cached(
            "SELECT m.id,s.session,x.root,m.submission_id,m.kind FROM message m
             JOIN submission s ON s.id=m.submission_id JOIN submission_source x ON x.submission_id=s.id
             WHERE m.withdrawn_at IS NULL AND m.read_at IS NULL AND m.sent_at IS NULL
               AND s.agent<>? AND s.session GLOB 'codex:*' ORDER BY m.id",
        )?;
        let mut rows = query.query([comsolq_shared::OWNER])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let session: String = row.get(1)?;
            let project: String = row.get(2)?;
            let label = format!("J{}", row.get::<_, i64>(3)?);
            let Some(thread) = thread_id(&session) else { continue };
            if self.retries.contains_key(&id) || self.taken(id) || self.reserved(Some(&session), &project, &label) {
                continue;
            }
            let message = notice(&label, &row.get::<_, String>(4)?);
            let wake = Wake { program: program.clone(), thread: thread.into(), message };
            self.sending = Some(id);
            return Ok(Some(wake));
        }
        Ok(None)
    }

    pub fn finish(&mut self, db: &Connection, sent: bool) -> Result<()> {
        if let Some(id) = self.sending.take() {
            if sent {
                acknowledge(db, id, "woken")?;
            } else {
                self.retries.insert(id, Instant::now() + Duration::from_secs(60));
            }
        }
        Ok(())
    }
}

// Messages are ordered by ID. A long message still shows its heading and where to read its details.
fn shown_through(report: &Report) -> i64 {
    let mut next = 0;
    let mut last = 0;
    if let Some(messages) = report.data["messages"].as_array() {
        for message in messages {
            if next >= super::TEXT_LIMIT {
                return last;
            }
            next += message["text"].as_str().unwrap_or_default().chars().count() + 1;
            last = message["id"].as_i64().unwrap_or_default();
        }
    }
    i64::MAX
}

pub(super) fn agent(session: &str) -> bool {
    ["claude:", "codex:"].iter().any(|prefix| session.strip_prefix(prefix).is_some_and(|id| !id.is_empty()))
}

fn thread_id(session: &str) -> Option<&str> {
    let thread = session.strip_prefix("codex:")?;
    (thread.len() == 36
        && thread
            .bytes()
            .enumerate()
            .all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }))
    .then_some(thread)
}

pub(super) fn notice(label: &str, kind: &str) -> String {
    let what = match kind {
        "ended" => "has ended",
        "decision" => "needs a decision",
        "warning" => "has a warning",
        _ => "has a result",
    };
    format!("COMSOL runner: {label} {what}. Read the message with comsolq inbox.")
}

fn acknowledge(db: &Connection, id: i64, way: &str) -> Result<()> {
    db.prepare_cached(
        "UPDATE message SET way=coalesce(way,?1),sent_at=coalesce(sent_at,?2),read_at=CASE WHEN ?1<>'woken' THEN ?2 END
         WHERE id=?3 AND read_at IS NULL AND withdrawn_at IS NULL AND (?1<>'woken' OR sent_at IS NULL)",
    )?
    .execute(params![way, now(), id])?;
    Ok(())
}

pub struct Wake {
    program: PathBuf,
    thread: String,
    message: String,
}

impl Wake {
    pub fn send(self) -> bool {
        self.run(|cmd| cmd.spawn().is_ok_and(|mut child| wait_for_sender(&mut child, SEND_TIMEOUT)))
    }

    fn run(self, sender: impl FnOnce(&mut Command) -> bool) -> bool {
        let mut cmd = Command::new(self.program);
        cmd.args(["queue", "--thread", &self.thread, "--message", &self.message])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        sender(&mut cmd)
    }
}

// Only the sender thread waits. Reap the process before releasing the single delivery slot.
fn wait_for_sender(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                let left = deadline.saturating_duration_since(Instant::now());
                std::thread::park_timeout(left.min(Duration::from_millis(100)));
            }
            _ => {
                if child.kill().is_err() {
                    return matches!(child.try_wait(), Ok(Some(status)) if status.success());
                }
                return child.wait().is_ok_and(|status| status.success());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::operations::mail;
    use crate::shared::example;

    const THREAD: &str = "12345678-0000-0000-0000-000000000001";

    fn fixture() -> (Connection, Context, Delivery) {
        let db = example::database();
        let ctx = Context {
            project: "/work/fan-noise".into(),
            session: Some(format!("codex:{THREAD}")),
            any: false,
            dry_run: false,
        };
        db.execute("UPDATE submission SET session=? WHERE id=1", [&ctx.session]).unwrap();
        db.execute("INSERT INTO submission_source VALUES(1,?)", [&ctx.project]).unwrap();
        db.execute_batch("INSERT INTO message(submission_id,kind,text,created_at) VALUES(1,'ended','Not a command',1)")
            .unwrap();
        let delivery = Delivery { codex: Some("fake sender".into()), ..Delivery::default() };
        (db, ctx, delivery)
    }

    #[test]
    fn only_configured_production_can_send_to_a_codex_thread() {
        let (db, _, mut delivery) = fixture();
        let mut silent = Delivery::default();
        silent.configure(tempfile::tempdir().unwrap().path());
        assert!(silent.next(&db).unwrap().is_none());
        for session in [
            None,
            Some(""),
            Some("owner"),
            Some("codex:"),
            Some("codex:--help"),
            Some("codex:malformed;"),
            Some("claude:session"),
            Some("wt:window"),
            Some(THREAD),
        ] {
            db.execute("UPDATE submission SET session=? WHERE id=1", [session]).unwrap();
            assert!(delivery.next(&db).unwrap().is_none());
        }
    }

    #[test]
    #[ignore = "started only by the sender timeout test"]
    fn stalled_sender() {
        std::thread::park_timeout(Duration::from_secs(10));
    }

    #[test]
    fn timeout_reaps_the_sender_and_releases_the_next_message() {
        let (db, _, mut delivery) = fixture();
        db.execute_batch("INSERT INTO message(submission_id,kind,text,created_at) VALUES(1,'warning','Later',2)")
            .unwrap();
        let first = delivery.next(&db).unwrap().unwrap();
        let sent = first.run(|_| {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "operations::delivery::tests::stalled_sender"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let sent = wait_for_sender(&mut child, Duration::from_millis(250));
            assert!(!child.try_wait().unwrap().unwrap().success());
            sent
        });
        assert!(!sent);
        delivery.finish(&db, sent).unwrap();
        assert_eq!(db.query_row("SELECT count(sent_at) FROM message", [], |r| r.get::<_, u32>(0)).unwrap(), 0);
        let second = delivery.next(&db).unwrap().unwrap();
        assert!(second.message.contains("warning"));
        delivery.finish(&db, true).unwrap();
        assert!(delivery.next(&db).unwrap().is_none());
        delivery.retries.clear();
        assert!(delivery.next(&db).unwrap().unwrap().message.contains("ended"));
    }

    #[test]
    fn a_failed_sender_retries_and_success_only_marks_sent() {
        let (mut db, ctx, mut delivery) = fixture();
        let check = |command: &mut Command| {
            assert_eq!(command.get_program(), "fake sender");
            let args: Vec<_> = command.get_args().collect();
            assert_eq!(
                args,
                [
                    "queue",
                    "--thread",
                    THREAD,
                    "--message",
                    "COMSOL runner: J1 has ended. Read the message with comsolq inbox."
                ]
            );
        };
        for success in [false, true] {
            let wake = delivery.next(&db).unwrap().unwrap();
            assert!(delivery.next(&db).unwrap().is_none());
            let sent = wake.run(|command| {
                check(command);
                success
            });
            delivery.finish(&db, sent).unwrap();
            assert!(delivery.next(&db).unwrap().is_none());
            delivery.retries.clear();
            let status: (bool, bool) = db
                .query_row("SELECT sent_at IS NOT NULL,read_at IS NOT NULL FROM message", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .unwrap();
            assert_eq!(status, (success, false));
        }
        let mut restarted = Delivery { codex: Some("fake sender".into()), ..Delivery::default() };
        assert!(restarted.next(&db).unwrap().is_none());
        let report = mail::inbox(&db, &ctx, false, &mut restarted).unwrap();
        assert_eq!(report.data["messages"][0]["sent"], true);
        let token = report.data["receipt"].as_u64().unwrap();
        restarted.receipt(&mut db, &ctx, token, false).unwrap();
        let writes = db.total_changes();
        restarted.receipt(&mut db, &ctx, token, false).unwrap();
        assert_eq!(db.total_changes(), writes);
        assert!(
            db.query_row("SELECT way='woken' AND read_at IS NOT NULL FROM message", [], |r| r.get::<_, bool>(0))
                .unwrap()
        );
    }

    #[test]
    fn a_pending_wait_blocks_wake_and_prefix_until_the_timeout_receipt() {
        let (mut db, ctx, mut delivery) = fixture();
        let mut report = Report { message: String::new(), data: json!({}), code: 4, undo: None };
        delivery.claim(&ctx, Some(&["J1".into()]), true, "wait", vec![], &mut report);
        assert!(delivery.next(&db).unwrap().is_none());
        assert_eq!(mail::inbox(&db, &ctx, false, &mut delivery).unwrap().data["messages"], json!([]));
        delivery.receipt(&mut db, &ctx, report.data["receipt"].as_u64().unwrap(), false).unwrap();
        assert!(delivery.next(&db).unwrap().is_some());
    }

    #[test]
    fn only_an_inactive_agent_in_the_exact_project_hands_off_mail() {
        let (db, ctx, mut delivery) = fixture();
        let other = Context { session: Some("claude:new".into()), ..ctx.clone() };
        delivery.visit(&ctx);
        let empty = |delivery: &mut Delivery, who: &Context| {
            assert_eq!(mail::inbox(&db, who, false, delivery).unwrap().data["messages"], json!([]));
        };
        empty(&mut delivery, &other);
        delivery.active.clear();
        empty(&mut delivery, &Context { project: "/another/fan-noise".into(), ..other.clone() });
        empty(&mut delivery, &Context { session: Some("wt:terminal".into()), ..other.clone() });
        db.execute("UPDATE message SET created_at=?", [now()]).unwrap();
        empty(&mut delivery, &other);
        db.execute("UPDATE message SET created_at=1", []).unwrap();
        let mail = mail::inbox(&db, &other, false, &mut delivery).unwrap();
        assert_eq!(mail.data["messages"][0]["own"], false);
        empty(&mut delivery, &ctx);
        // An abandoned command loses its claim, never the durable message.
        for claim in delivery.claims.values_mut() {
            claim.until = Instant::now();
        }
        delivery.expire();
        assert_eq!(mail::inbox(&db, &ctx, false, &mut delivery).unwrap().data["messages"][0]["own"], true);
    }
}
