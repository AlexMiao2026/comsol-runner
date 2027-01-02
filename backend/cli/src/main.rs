//! The CLI shares page text with both desktop apps.

mod bridge;
mod experiments;
mod files;
mod projects;
mod queue;
mod settings;
mod shared;

#[cfg(test)]
mod tests;

use shared::{Args, Failure, Output, Runner};
use std::process::ExitCode;

const HELP: &str = "\
comsolq submit FILE ... [name=value ...] [--project NAME] [--name TITLE]
                   [--each name=a,b] [--runs CSV] [--tell end|first|each] [--request-id KEY]
                   [--python NAME] [--requires numpy,scipy] [--input FILE] ... [--output PATTERN] ...
                   [--experiment ID | --round N | --new-round] [--project-code CODE]
                   [--task N] [--set N] [--task-key KEY] [--set-key KEY] [--machines win,mac]
                   [--machine NAME|auto] [--retries N]
comsolq retries [--default N]    new jobs start with one retry unless changed
comsolq measure FILE [name=value ...]   or   measure --unknowns N --kind sweep|load|eigen
comsolq [list] [--mine|--project NAME] [--state STATE] [--search TEXT] [--ended --last 1d]
               [--experiment ID | --project-code CODE [--round N [--task N [--set N]]]]
comsolq progress [--project NAME|--all-projects|--batch JOB] [--eta] [--json]
comsolq watch [--project NAME] [--reconnect] [--after CURSOR] [--json]
comsolq timeline [--json]               or   timeline import FILE --source LABEL
comsolq timeline --slots --json [--span MINUTES] [--compress-idle]
                               [--lane-height ID=PIXELS ...]
                               [--focus FRACTION] [--zoom STEPS [--at FRACTION]]
                               [--earlier|--later]    +1 halves the duration, -1 doubles it
comsolq show JOB|EXPERIMENT ... [--log --lines 40|--follow]
comsolq wait [JOB ...] [--for 25m]      or   wait --wake
comsolq inbox [--all]
comsolq set|again JOB ... [--priority cutoff|high|medium|low] [--cores N] [--memory GB] [--machine NAME]
                          [--gpu on|off] [--retries N] [--keep-model [off]]    use auto to clear a fixed choice
            set only     [--expect JSON]    array of editState values from show --json, in run order
comsolq move JOB ... --first|--last|--before JOB|--after JOB [--machine NAME]
                     [--priority cutoff|high|medium|low]
comsolq pause|resume [JOB ...]          without jobs this controls the whole queue
comsolq stop JOB ...|--mine [--waiting-only] [--kill] [--note TEXT]
comsolq projects [NAME] [--json]
comsolq project list [--json]
comsolq project register [--code CODE] [--name NAME]
comsolq project link JOB --experiment ID
comsolq files [JOB] [--mine|--project NAME] [--older 30d] [--search TEXT] [--sort KIND]
comsolq fetch JOB ... [KIND ...] --to DIR [--replace]
comsolq clean JOB ...|--older 30d KIND ... [--unfetched] [--preview TOKEN]
comsolq clean --file PATH [--file PATH ...] [--unfetched] (--dry-run | --preview TOKEN)
comsolq python [--json]                 Python environments on each computer
comsolq machine [NAME]                  the computers and their limits
comsolq machine NAME --code CODE
comsolq machine NAME [--cores N] [--memory GB] [--memory-hold PERCENT] [--memory-freeze PERCENT] [--memory-stop PERCENT] [--gpu on|off] [--keep-free GB] [--pause|--resume]
comsolq machine NAME --reconnect|--stop-helper    owner on the queue computer only
comsolq machine add NAME --ssh ADDRESS  or   machine check|remove NAME
comsolq recording [--machine NAME] [--on|--off] [--interval 2|5|10]    system memory use and pressure
comsolq undo NUMBER
comsolq engine [status|log [--lines N]|start|stop|restart|install [--window PATH] [--helper]|uninstall]
comsolq help COMMAND                    details and examples, or help agent for the guide

--json      the same answer in fields
--as NAME   the name shown next to your changes
--dry-run   preview a change
--any       allow changes to jobs from other projects";

fn main() -> ExitCode {
    let typed: Vec<String> = std::env::args().skip(1).collect();
    if typed == ["--version"] {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if typed.first().is_some_and(|command| command == "bridge") {
        return bridge::run(&typed[1..]);
    }
    let mut args = Args::new(typed.clone());
    let json = args.flag("--json");
    match run(&typed, args, json) {
        Ok(code) => code.into(),
        Err(failure) => {
            if json {
                println!("{}", serde_json::json!({ "error": failure.text, "code": failure.code }))
            } else {
                eprintln!("{}", failure.text)
            }
            failure.code.into()
        }
    }
}

fn run(typed: &[String], mut args: Args, json: bool) -> Result<u8, Failure> {
    let runner = Runner::new(&mut args, typed, json)?;
    let command = if args.flag("--help") { Some("help".into()) } else { args.command() };
    let command = command.as_deref();
    let mut output = match command {
        None | Some("list") => queue::list(&runner, args),
        Some("progress") => queue::progress(&runner, args),
        Some("watch") => return queue::watch(&runner, args),
        Some("timeline") => queue::timeline(&runner, args),
        Some("submit") => queue::submit(&runner, args),
        Some("measure") => runner.work(queue::measure(args)?),
        Some("show") => queue::show(&runner, args),
        Some("retries") => {
            let default = args.number("--default")?;
            args.done()?;
            runner.work(comsolq_shared::work::Action::Retries { default })
        }
        Some("set") => runner.work(queue::change(args, false)?),
        Some("again") => runner.work(queue::change(args, true)?),
        Some("move") => runner.work(queue::move_jobs(args)?),
        Some("stop") => runner.work(queue::stop(args)?),
        Some("wait") => queue::wait(&runner, args),
        Some("inbox") => runner.work(queue::inbox(args)?),
        Some("pause") => queue::pause(&runner, args, true),
        Some("resume") => queue::pause(&runner, args, false),
        Some("projects") => projects::projects(&runner, args).map(Output::success),
        Some("project") => experiments::project_command(&runner, args),
        Some("files") => files::files(&runner, args).map(Output::success),
        Some("fetch") => runner.work(files::fetch(args)?),
        Some("clean") => runner.work(files::clean(args)?),
        Some("python") => settings::python(&runner, args),
        Some("machine") => settings::machine(&runner, args),
        Some("recording") => settings::recording(&runner, args),
        Some("engine") => settings::engine(&runner, args),
        Some("undo") => runner.undo(args).map(Output::success),
        Some("help") => help(args, json),
        Some(other) => Err(Failure::refused(format!("There is no command \"{other}\". `comsolq help` names them."))),
    }?;
    if !matches!(command, Some("wait" | "inbox" | "help" | "engine" | "timeline" | "progress")) {
        runner.prefix(&mut output);
    }
    runner.print(&output, command == Some("wait") && typed.iter().any(|word| word == "--wake"));
    Ok(output.code)
}

fn help(mut args: Args, json: bool) -> Result<Output, Failure> {
    let topic = args.word();
    args.done()?;
    let guide = include_str!("../../../docs/agents/commands.md").replace("\r\n", "\n");
    let text = match topic.as_deref() {
        None => HELP,
        Some("agent") => include_str!("../../../docs/agents/README.md"),
        Some(topic) => {
            let heading = if matches!(topic, "pause" | "resume") { "pause and resume" } else { topic };
            let section = guide
                .split_once(&format!("\n### {heading}\n"))
                .ok_or_else(|| Failure::refused(format!("There is no help for \"{topic}\".")))?
                .1;
            section.split("\n##").next().unwrap_or_default()
        }
    }
    .trim();
    Ok(Output::success(if json { serde_json::json!({"help": text}).to_string() } else { text.into() }))
}
