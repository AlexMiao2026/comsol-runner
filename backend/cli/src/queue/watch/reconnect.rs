//! A notice is only a wake-up. Resume from the last flushed change even if
//! several notices coalesced, a read timed out or the helper went away.
use super::{Failure, Frame, Runner, Scope, output_error, write};
use crate::shared::transient;
use comsolq_shared::connection::{Connection, SILENCE, Unreachable};
use comsolq_shared::queue::Request::Changes;
use comsolq_shared::{Answer, Request};
use serde::Deserialize;
use std::io;
use std::thread;
use std::time::Duration;

const FIRST: Duration = Duration::from_millis(250);
const MAX: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
struct Page {
    events: Vec<Frame<'static>>,
    cursor: String,
    more: bool,
}

struct Subscription {
    notices: Connection,
    reports: Connection,
}

impl Subscription {
    fn open(runner: &Runner) -> Result<Self, Unreachable> {
        let mut notices = Connection::open(&runner.home)?;
        notices.wait_at_most(Some(SILENCE))?;
        notices.send(&runner.call(Request::Notify))?;
        let reports = Connection::open(&runner.home)?;
        reports.wait_at_most(Some(SILENCE))?;
        Ok(Self { notices, reports })
    }

    fn next(
        &mut self,
        runner: &Runner,
        scope: &Scope,
        after: Option<String>,
        more: bool,
    ) -> Result<Answer, Unreachable> {
        // Subscribe before the initial query. Drain a backlog without waiting for another notice.
        if !more {
            let answer = self.notices.receive()?.ok_or(Unreachable::NotRunning)?;
            if !matches!(answer, Answer::Notice) {
                return Ok(answer);
            }
        }
        self.reports.send(&runner.call(Changes { project: scope.0.clone(), after }.into()))?;
        self.reports.receive()?.ok_or(Unreachable::NotRunning)
    }
}

pub(super) fn run(runner: &Runner, scope: Scope, mut cursor: Option<String>) -> Result<u8, Failure> {
    if cursor.as_ref().is_some_and(|c| c.len() != 32 || !c.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(Failure::refused("Use the cursor from a watch event for --after."));
    }
    let mut out = io::stdout().lock();
    let mut delay = FIRST;
    loop {
        let mut catch_up = cursor.is_some();
        let mut more = false;
        let error = 'session: {
            let mut stream = match Subscription::open(runner) {
                Ok(stream) => stream,
                Err(error) => break 'session error,
            };
            loop {
                let answer = match stream.next(runner, &scope, cursor.clone(), more) {
                    Ok(answer) => answer,
                    Err(error) => break error,
                };
                let page: Page = match answer {
                    Answer::Report(report) => serde_json::from_value(report.data)
                        .map_err(|e| Failure::refused(format!("Invalid watch report. {e}")))?,
                    Answer::Refused { message } => return Err(Failure::refused(message)),
                    _ => return Err(Failure::refused("Expected a page of job changes.")),
                };
                delay = FIRST;
                for mut frame in page.events {
                    frame.replayed = catch_up && frame.reset.as_deref() != Some("cursorUnavailable");
                    if let Err(error) = write(&frame, &mut out, runner.json) {
                        return output_error(error);
                    }
                }
                cursor = Some(page.cursor);
                more = page.more;
                catch_up &= more;
            }
        };
        if !transient(&error) {
            return Err(error.into());
        }
        thread::park_timeout(delay);
        delay = (delay * 2).min(MAX);
    }
}
