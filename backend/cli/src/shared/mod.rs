//! What the commands of all pages use: arguments, the way to the engine, tables.

mod args;
mod table;
mod work;

pub use args::{Args, absolute, job};
pub use table::table;
pub use work::Output;
pub(crate) use work::transient;

use comsolq_shared::connection::{self, Unreachable};
use comsolq_shared::work::Context;
use comsolq_shared::{Answer, Call, OWNER, Request, State};
use serde_json::{Value, json};
use std::cell::Cell;
use std::env;
use std::path::{Path, PathBuf};

/// Nothing was done, and this is why.
#[derive(Debug)]
pub struct Failure {
    pub text: String,
    pub code: u8,
}

impl Failure {
    pub fn refused(text: impl Into<String>) -> Self {
        Self { text: text.into(), code: 2 }
    }
}

impl From<Unreachable> for Failure {
    fn from(why: Unreachable) -> Self {
        let next = if matches!(why, Unreachable::NotRunning) { "\nnext: comsolq engine start" } else { "" };
        Self { text: format!("{why}{next}"), code: 5 }
    }
}

/// The engine, and how the answer is wanted.
pub struct Runner {
    pub home: PathBuf,
    pub json: bool,
    pub context: Context,
    who: String,
    command: String,
    receipt: Cell<Option<u64>>,
}

impl Runner {
    pub fn new(args: &mut Args, typed: &[String], json: bool) -> Result<Self, Failure> {
        let quoted = |word: &String| if word.contains(' ') { format!("\"{word}\"") } else { word.clone() };
        let command = ["comsolq".to_owned()].into_iter().chain(typed.iter().map(quoted)).collect::<Vec<_>>().join(" ");
        let (program, session) = caller();
        let who = args.value("--as")?.unwrap_or_else(|| program.into());
        let cwd = env::current_dir()
            .and_then(|path| path.canonicalize())
            .map_err(|why| Failure::refused(format!("Cannot find your project: {why}")))?;
        let project = root(&cwd).to_str().ok_or_else(|| Failure::refused("The project path is not valid Unicode."))?;
        let context =
            Context { project: project.to_owned(), session, any: args.flag("--any"), dry_run: args.flag("--dry-run") };
        Ok(Self { home: connection::home(), json, who, command, context, receipt: Cell::new(None) })
    }

    pub(crate) fn call(&self, request: Request) -> Call {
        Call { who: self.who.clone(), command: Some(self.command.clone()), request }
    }

    pub fn ask(&self, request: impl Into<Request>) -> Result<Answer, Failure> {
        let call = self.call(request.into());
        match connection::ask(&self.home, &call)? {
            Answer::Refused { message } => Err(Failure::refused(message)),
            answer => Ok(answer),
        }
    }

    pub fn state(&self) -> Result<State, Failure> {
        match self.ask(Request::State)? {
            Answer::State(state) => Ok(*state),
            _ => Err(Failure::refused("The engine gave another answer than the state.")),
        }
    }

    /// Asks for a change and says what came of it.
    pub fn change(&self, request: impl Into<Request>) -> Result<String, Failure> {
        let request = request.into();
        if self.context.dry_run && !matches!(request, Request::Undo { .. }) {
            return Err(Failure::refused("This command has no preview. Nothing changed."));
        }
        let Answer::Done { message, undo } = self.ask(request)? else {
            return Err(Failure::refused("The engine did not say whether it is done."));
        };
        if self.json {
            return Ok(json!({ "message": message, "undo": undo }).to_string());
        }
        Ok(undo.map_or(message.clone(), |number| format!("{message}\nundo: comsolq undo {number}")))
    }

    pub fn undo(&self, mut args: Args) -> Result<String, Failure> {
        let number = args.word().and_then(|number| number.parse().ok());
        args.done()?;
        let number = number
            .ok_or_else(|| Failure::refused("Which change? Its number is in the answer to it: comsolq undo 812"))?;
        self.change(Request::Undo { number, context: self.context.clone() })
    }
}

/// Some fields of the state, as JSON.
pub fn fields(state: &State, names: &[&str]) -> String {
    let all = serde_json::to_value(state).unwrap_or_default();
    let some: serde_json::Map<String, Value> =
        names.iter().map(|name| ((*name).to_owned(), all[*name].clone())).collect();
    Value::from(some).to_string()
}

/// Both products name their session to the commands they run.
fn caller() -> (&'static str, Option<String>) {
    identify(|key| env::var(key).ok())
}

fn identify(get: impl Fn(&str) -> Option<String>) -> (&'static str, Option<String>) {
    let known = [
        ("CLAUDE_CODE_SESSION_ID", "Claude Code", "claude"),
        ("CODEX_THREAD_ID", "Codex", "codex"),
        ("WT_SESSION", OWNER, "wt"),
        ("TERM_SESSION_ID", OWNER, "terminal"),
    ];
    known
        .into_iter()
        .find_map(|(variable, name, provider)| {
            get(variable).filter(|id| !id.trim().is_empty()).map(|id| (name, Some(format!("{provider}:{id}"))))
        })
        .unwrap_or((OWNER, None))
}

fn root(cwd: &Path) -> &Path {
    cwd.ancestors()
        .find(|dir| dir.join("AGENTS.md").is_file())
        .or_else(|| cwd.ancestors().find(|dir| dir.join(".git").exists()))
        .unwrap_or(cwd)
}
