//! Subscribe before querying so a completion cannot be missed.

use super::{Failure, Runner};
use comsolq_shared::connection::{self, Connection, SILENCE, Unreachable};
use comsolq_shared::work::{Action, Report, Request};
use comsolq_shared::{Answer, Call, Request as Any, State};
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct Output {
    pub text: String,
    pub code: u8,
}

impl Output {
    pub fn success(text: String) -> Self {
        Self { text, code: 0 }
    }

    fn print(&self) {
        if !self.text.is_empty() {
            println!("{}", self.text);
        }
    }
}

impl Runner {
    /// A closed pipe must leave mail unread. The engine expires an abandoned claim.
    pub fn print(&self, output: &Output, hook: bool) {
        if hook && output.code == 0 {
            return;
        }
        let written = if hook && !self.json {
            write_answer(io::stderr().lock(), &output.text)
        } else {
            write_answer(io::stdout().lock(), &output.text)
        };
        if written.is_ok()
            && let Some(token) = self.receipt.take()
            && let Err(error) = self.report(Action::Receipt { token, json: self.json })
        {
            eprintln!("The message may appear again. {}", error.text);
        }
    }

    pub fn prefix(&self, output: &mut Output) {
        if self.context.dry_run || self.context.session.is_none() {
            return;
        }
        // The command may already have committed. A lost inbox connection cannot undo it.
        if let Ok(report) = self.report(Action::Prefix)
            && let Some(token) = report.data["receipt"].as_u64()
            && add_messages(output, &report, self.json)
        {
            self.receipt.set(Some(token));
        }
    }

    pub fn list_state(&self, mine: bool) -> Result<State, Failure> {
        let mut state = self.state()?;
        if mine {
            let mut report = self.report(Action::Mine)?;
            if report.code != 0 {
                return Err(Failure::refused(report.message));
            }
            let ids: HashSet<String> = serde_json::from_value(report.data["ids"].take())
                .map_err(|_| Failure::refused("The engine did not name the jobs of this project."))?;
            state.jobs.retain(|job| ids.contains(job.submission()));
            state.batches.retain(|batch| ids.contains(&batch.id));
            state.folders.retain(|folder| ids.contains(&folder.id));
            state.projects.retain(|name| state.jobs.iter().any(|job| job.project == *name));
        }
        Ok(state)
    }

    pub fn work(&self, action: Action) -> Result<Output, Failure> {
        let retries = match &action {
            Action::Submit(submit) => submit.change.retries,
            Action::Again { change, .. } | Action::Set { change, .. } | Action::GuardedSet { change, .. } => {
                change.retries
            }
            _ => None,
        };
        if retries.is_some() && self.state()?.retry_version != 1 {
            return Err(Failure::refused("This engine does not support --retries. Nothing changed."));
        }
        let report = self.report(action)?;
        Ok(self.render(report))
    }

    fn report(&self, action: Action) -> Result<Report, Failure> {
        match self.ask(Request { context: self.context.clone(), action })? {
            Answer::Report(report) => Ok(*report),
            _ => Err(Failure::refused("The engine did not give a report.")),
        }
    }

    fn render(&self, mut report: Report) -> Output {
        if let Some(data) = report.data.as_object_mut()
            && let Some(receipt) = data.remove("receipt")
        {
            self.receipt.set(receipt.as_u64());
        }
        let text = if self.json {
            serde_json::json!(report).to_string()
        } else if let Some(number) = report.undo {
            format!("{}\nundo: comsolq undo {number}", report.message)
        } else {
            report.message
        };
        Output { text, code: report.code }
    }

    pub fn watch(&self, action: Action, limit: Option<Duration>) -> Result<Output, Failure> {
        if limit == Some(Duration::ZERO) {
            return self.work(action);
        }
        let start = Instant::now();
        let follow = matches!(action, Action::Show { follow: true, .. });
        let reconnect = matches!(action, Action::Wait { wake: false, .. });
        let query = self.call(Request { context: self.context.clone(), action }.into());
        let watch = self.call(Any::Notify);
        let home = self.home.clone();
        // Windows sockets can outlast their timeouts. Enforce one deadline across handshakes, reconnects and queries.
        let (send, reports) = sync_channel(0);
        thread::spawn(move || {
            let mut established = false;
            while limit.is_none_or(|total| start.elapsed() < total) {
                let result = subscribe(&home, &watch, &query, &send, follow, &mut established);
                let Err(error) = result else { break };
                if !reconnect || !established || !transient(&error) {
                    let _ = send.send(Err(error.into()));
                    break;
                }
                thread::park_timeout(Duration::from_millis(250));
            }
        });
        let mut last_line = None;
        let mut latest = None;
        loop {
            let report = match limit {
                Some(total) => match reports.recv_timeout(total.saturating_sub(start.elapsed())) {
                    Ok(result) => result?,
                    Err(_) => {
                        return latest.map(|report| self.render(report)).ok_or_else(|| Unreachable::NotRunning.into());
                    }
                },
                None => reports.recv().map_err(|_| Unreachable::NotRunning)??,
            };
            if !pending(&report, follow) {
                return Ok(self.render(report));
            }
            if follow && last_line.as_ref() != Some(&report.message) {
                last_line = Some(report.message.clone());
                self.render(report.clone()).print();
            }
            latest = Some(report);
        }
    }
}

fn write_answer(mut stream: impl Write, text: &str) -> io::Result<()> {
    if !text.is_empty() {
        writeln!(stream, "{text}")?;
    }
    stream.flush()
}

fn add_messages(output: &mut Output, report: &Report, json: bool) -> bool {
    if json {
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&output.text) else { return false };
        if !value.is_object() {
            return false;
        }
        value["messages"] = report.data["messages"].clone();
        output.text = value.to_string();
    } else {
        output.text = format!("message: {}\n{}", report.message, output.text);
    }
    true
}

pub(crate) fn transient(error: &Unreachable) -> bool {
    match error {
        Unreachable::NotRunning => true,
        Unreachable::OtherVersion { .. } => false,
        Unreachable::Broken(e) => matches!(
            e.kind(),
            io::ErrorKind::BrokenPipe
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::NotConnected
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
        ),
    }
}

fn pending(report: &Report, follow: bool) -> bool {
    report.code == 4 && (follow || report.data["pending"] == true)
}

fn subscribe(
    home: &Path,
    watch: &Call,
    query: &Call,
    send: &SyncSender<Result<Report, Failure>>,
    follow: bool,
    established: &mut bool,
) -> Result<(), Unreachable> {
    let mut stream = Connection::open(home)?;
    stream.wait_at_most(Some(SILENCE))?;
    stream.send(watch)?;
    loop {
        // Get a state before asking, including on reconnect, so a change cannot fall in a gap.
        let result = match stream.receive::<Answer>()?.ok_or(Unreachable::NotRunning)? {
            Answer::Notice => match connection::ask(home, query)? {
                Answer::Report(report) => Ok(*report),
                Answer::Refused { message } => Err(Failure::refused(message)),
                _ => Err(Failure::refused("The engine did not give a report.")),
            },
            _ => Err(Failure::refused("The engine did not send the state.")),
        };
        let more = result.as_ref().is_ok_and(|report| pending(report, follow));
        if send.send(result).is_err() || !more {
            return Ok(());
        }
        *established = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use comsolq_shared::connection::Listener;
    use serde_json::json;
    use std::{env, fs};

    #[test]
    fn a_pending_wait_resubscribes_but_keeps_its_original_deadline() {
        for (name, reconnect) in [("back", true), ("lost", false)] {
            let mut runner = Runner::new(&mut super::super::Args::new(vec![]), &[], false).unwrap();
            runner.home = env::temp_dir().join(format!("cq-{}-{name}", std::process::id()));
            fs::create_dir(&runner.home).unwrap();
            let listener = Listener::bind(&runner.home).unwrap();
            let (done, ended) = std::sync::mpsc::channel();
            let engine = thread::spawn(move || {
                for round in 0..2 {
                    let mut stream = listener.accept().unwrap();
                    assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Any::Notify);
                    if round == 1 && !reconnect {
                        // Stall during registration. A fresh deadline on reconnect would wait too long.
                        ended.recv_timeout(Duration::from_secs(2)).unwrap();
                        break;
                    }
                    stream.send(&Answer::Notice).unwrap();
                    let mut status = listener.accept().unwrap();
                    let Any::Work(request) = status.receive::<Call>().unwrap().unwrap().request else { panic!() };
                    assert!(matches!(request.action, Action::Wait { wake: false, .. }));
                    let report = Report {
                        message: if round == 0 { "still running" } else { "done" }.into(),
                        code: if round == 0 { 4 } else { 0 },
                        data: json!({"pending":round == 0}),
                        undo: None,
                    };
                    status.send(&Answer::Report(Box::new(report))).unwrap();
                }
            });
            let started = Instant::now();
            let action = Action::Wait { jobs: vec!["J1".into()], wake: false };
            let output = runner.watch(action, Some(Duration::from_millis(600))).unwrap();
            if reconnect {
                assert_eq!((output.code, output.text.as_str()), (0, "done"));
            } else {
                done.send(()).unwrap();
                assert_eq!((output.code, output.text.as_str()), (4, "still running"));
                assert!(started.elapsed() >= Duration::from_millis(600));
                assert!(started.elapsed() < Duration::from_millis(825));
            }
            engine.join().unwrap();
            for file in ["engine.sock", "engine.lock"] {
                fs::remove_file(runner.home.join(file)).unwrap();
            }
            fs::remove_dir(&runner.home).unwrap();
        }
    }

    #[test]
    fn prefixes_keep_the_command_code_and_json_data() {
        let report = Report { message: "J3 ended.".into(), data: json!({"messages":[{"id": 3}]}), code: 0, undo: None };
        let mut output = Output { text: r#"{"code":1,"data":{"jobs":["J4"]}}"#.into(), code: 1 };
        assert!(add_messages(&mut output, &report, true));
        let value: serde_json::Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(value, json!({"code":1, "data":{"jobs":["J4"]}, "messages":[{"id":3}]}));
        assert_eq!(output.code, 1);
        let mut plain = Output::success("J4 submitted.".into());
        assert!(add_messages(&mut plain, &report, false));
        assert_eq!(plain.text, "message: J3 ended.\nJ4 submitted.");
    }

    #[test]
    fn providers_and_terminals_have_separate_identities() {
        let caller = |keys: &[&str]| super::super::identify(|key| keys.contains(&key).then(|| "test".to_owned()));
        assert_eq!(caller(&["CODEX_THREAD_ID", "WT_SESSION"]), ("Codex", Some("codex:test".into())));
        assert_eq!(caller(&["CLAUDE_CODE_SESSION_ID"]), ("Claude Code", Some("claude:test".into())));
        assert_eq!(caller(&["WT_SESSION"]).1, Some("wt:test".into()));
        assert_eq!(caller(&["TERM_SESSION_ID"]).1, Some("terminal:test".into()));
        assert_eq!(caller(&[]).1, None);
    }
}
