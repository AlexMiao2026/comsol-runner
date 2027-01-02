//! The command reads local project defaults. Only the queue assigns numbers.
use crate::shared::{Args, Failure, Output, Runner, table};
use comsolq_shared::experiment::{ExperimentSpec, code, valid_selector};
use comsolq_shared::work::Action;
use serde::Deserialize;
use std::{fs, io, path::Path};

pub fn label(display: &str, job: &str) -> String {
    if display == job { job.to_owned() } else { format!("{display} ({job})") }
}

#[derive(Deserialize)]
struct Config {
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    code: String,
    name: Option<String>,
}

fn config(root: &str) -> Result<Option<Project>, Failure> {
    let path = Path::new(root).join("comsolq.toml");
    let text = match fs::read_to_string(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Failure::refused(format!("Cannot read {}: {e}", path.display()))),
        Ok(text) => text,
    };
    let config: Config = basic_toml::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| Failure::refused(format!("Invalid {}: {e}", path.display())))?;
    Ok(Some(config.project))
}

fn project(root: &str, explicit: Option<String>, name: Option<String>) -> Result<Project, Failure> {
    let local = config(root)?;
    let configured = local.as_ref().map(|p| p.code.as_str());
    let raw = explicit.as_deref().or(configured).ok_or_else(|| {
        Failure::refused("Give the project code on the command line or in [project] in comsolq.toml.")
    })?;
    let code = code(raw).map_err(Failure::refused)?;
    if configured.is_some_and(|other| !other.eq_ignore_ascii_case(&code)) {
        return Err(Failure::refused("The requested project code differs from comsolq.toml."));
    }
    let configured_name = local.and_then(|p| p.name);
    if let (Some(name), Some(other)) = (&name, &configured_name)
        && !name.eq_ignore_ascii_case(other)
    {
        return Err(Failure::refused("The requested project name differs from comsolq.toml."));
    }
    Ok(Project { code, name: name.or(configured_name) })
}

pub fn project_command(runner: &Runner, args: Args) -> Result<Output, Failure> {
    if let Some(action) = command(&runner.context.project, args)? {
        return runner.work(action);
    }
    let state = runner.state()?;
    Ok(Output::success(if runner.json {
        serde_json::json!({"projectCodes":state.project_codes}).to_string()
    } else if state.project_codes.is_empty() {
        "No project codes registered.".into()
    } else {
        let rows: Vec<_> = state.project_codes.into_iter().map(|(code, name)| vec![code, name]).collect();
        table(&rows, &[])
    }))
}

pub fn command(root: &str, mut args: Args) -> Result<Option<Action>, Failure> {
    match args.command().as_deref() {
        Some("list") => {
            args.done()?;
            return Ok(None);
        }
        Some("link") => {
            let experiment = args.required("--experiment")?;
            ExperimentSpec::parse(&experiment).map_err(Failure::refused)?;
            let [job] = args.jobs(true)?.try_into().map_err(|_| Failure::refused("Name one exact job."))?;
            return Ok(Some(Action::LinkExperiment { job, experiment }));
        }
        Some("register") => {}
        _ => return Err(Failure::refused("Use project list, project register or project link.")),
    }
    let project = project(root, args.value("--code")?, args.value("--name")?)?;
    args.done()?;
    let name = project.name.or_else(|| Path::new(root).file_name()?.to_str().map(str::to_owned));
    let name = name.ok_or_else(|| Failure::refused("Give the project name with --name."))?;
    Ok(Some(Action::RegisterProject { code: project.code, name }))
}

fn number(args: &mut Args, flag: &str) -> Result<Option<u32>, Failure> {
    let value = args.number(flag)?;
    if value == Some(0) {
        return Err(Failure::refused(format!("{flag} starts at 1.")));
    }
    Ok(value)
}

pub fn submission(
    root: &str,
    args: &mut Args,
    name: &mut Option<String>,
    single_machine: bool,
) -> Result<Option<ExperimentSpec>, Failure> {
    let id = args.value("--experiment")?;
    let requested = args.value("--project-code")?;
    let round = number(args, "--round")?;
    let new = args.flag("--new-round");
    let task = number(args, "--task")?;
    let parameter_set = number(args, "--set")?;
    let task_key = args.value("--task-key")?;
    let parameter_key = args.value("--set-key")?;
    let targets = args.value("--machines")?;
    if id.is_none() && round.is_none() && !new {
        if requested.is_some()
            || task.is_some()
            || parameter_set.is_some()
            || task_key.is_some()
            || parameter_key.is_some()
            || targets.is_some()
        {
            return Err(Failure::refused("Give --experiment, --round or --new-round for a numbered submission."));
        }
        return Ok(None);
    }
    let mut spec = if let Some(id) = id {
        if round.is_some() || new || task.is_some() || parameter_set.is_some() || requested.is_some() {
            return Err(Failure::refused("--experiment already specifies the project code, round, task and set."));
        }
        ExperimentSpec::parse(&id).map_err(Failure::refused)?
    } else {
        if new && round.is_some() {
            return Err(Failure::refused("Choose --new-round or --round."));
        }
        ExperimentSpec { round: round.unwrap_or(0), task, parameter_set, ..ExperimentSpec::default() }
    };
    let explicit = requested.or_else(|| (!spec.code.is_empty()).then(|| spec.code.clone()));
    let selected = project(root, explicit, name.take())?;
    *name = selected.name;
    spec.name = name.clone().unwrap_or_default();
    spec.code = selected.code;
    spec.task_key = task_key;
    spec.parameter_key = parameter_key;
    if let Some(targets) = targets {
        if single_machine {
            return Err(Failure::refused("Choose --machines or --machine."));
        }
        for target in targets.split(',').map(str::trim) {
            if target.is_empty()
                || target.eq_ignore_ascii_case("auto")
                || spec.machines.iter().any(|m| m.eq_ignore_ascii_case(target))
            {
                return Err(Failure::refused("Give distinct computer names separated by commas in --machines."));
            }
            spec.machines.push(target.to_owned());
        }
    }
    spec.validate().map_err(Failure::refused)?;
    Ok(Some(spec))
}

pub fn selector(args: &mut Args) -> Result<Option<String>, Failure> {
    if let Some(id) = args.value("--experiment")? {
        if !valid_selector(&id) {
            return Err(Failure::refused("Give an experiment prefix or display ID, such as FN8.2 or FN8.2.1-W."));
        }
        return Ok(Some(id));
    }
    let Some(raw) = args.value("--project-code")? else { return Ok(None) };
    let mut id = code(&raw).map_err(Failure::refused)?;
    if let Some(round) = number(args, "--round")? {
        id.push_str(&round.to_string());
        for flag in ["--task", "--set"] {
            let Some(n) = number(args, flag)? else { break };
            id.push('.');
            id.push_str(&n.to_string());
        }
    }
    Ok(Some(id))
}
