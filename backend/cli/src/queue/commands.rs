//! The command line names jobs and inputs. The engine checks them and builds the runs.

use crate::shared::{Args, Failure, Output, Runner, absolute, job};
use comsolq_shared::python::{PythonJob, is_script};
use comsolq_shared::queue::{Gpu, Param, Priority, Request};
use comsolq_shared::work::{Action, Changes, Choice, EditState, Measure, ModelKind, Place, Submit, Tell};
use std::time::Duration;

pub fn pause(runner: &Runner, args: Args, paused: bool) -> Result<Output, Failure> {
    let jobs = args.jobs(false)?;
    if jobs.is_empty() && runner.context.dry_run {
        let current = runner.state()?.paused;
        let message = match (current, paused) {
            (true, true) => "The queue is already paused.",
            (false, false) => "The queue is already running.",
            (false, true) => "Would pause the queue. Running jobs would go on.",
            (true, false) => "Would resume the queue. Waiting jobs could start.",
        };
        Ok(Output::success(if runner.json {
            serde_json::json!({"message": message, "paused": paused, "changed": false}).to_string()
        } else {
            message.into()
        }))
    } else if jobs.is_empty() {
        runner.change(Request::Pause { paused }).map(Output::success)
    } else {
        runner.work(Action::Pause { jobs, paused })
    }
}

pub fn wait(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let limit = args.seconds("--for")?.map(Duration::from_secs);
    let wake = args.flag("--wake");
    let jobs = args.jobs(false)?;
    if wake && (limit.is_some() || !jobs.is_empty()) {
        return Err(Failure::refused("Use wait --wake on its own."));
    }
    let action = Action::Wait { jobs, wake };
    runner.watch(action, limit)
}

pub fn show(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let follow = args.flag("--follow");
    let log = args.flag("--log");
    let lines = args.number("--lines")?.or(log.then_some(40));
    if lines == Some(0) || (follow && lines.is_some()) {
        return Err(Failure::refused("Use --follow or --log with a positive number of lines."));
    }
    let mut jobs = Vec::new();
    while let Some(word) = args.word() {
        if !comsolq_shared::work::valid_job_id(&word) && !comsolq_shared::experiment::valid_selector(&word) {
            return Err(Failure::refused(format!("Expected a job or experiment, got \"{word}\".")));
        }
        jobs.push(word);
    }
    args.done()?;
    if jobs.is_empty() {
        return Err(Failure::refused("Name at least one job or experiment."));
    }
    let action = Action::Show { jobs, lines, follow };
    if follow { runner.watch(action, None) } else { runner.work(action) }
}

pub fn inbox(mut args: Args) -> Result<Action, Failure> {
    let all = args.flag("--all");
    args.done()?;
    Ok(Action::Inbox { all })
}

pub fn change(mut args: Args, again: bool) -> Result<Action, Failure> {
    let change = changes(&mut args)?;
    let guard = if again { None } else { args.value("--expect")? };
    let jobs = args.jobs(true)?;
    if again {
        Ok(Action::Again { jobs, change })
    } else if change == Changes::default() {
        Err(Failure::refused("Say what to set, for example --cores 8 or --priority high."))
    } else if let Some(guard) = guard {
        let expected: Vec<EditState> = serde_json::from_str(&guard)
            .map_err(|_| Failure::refused("Give --expect an array of complete editState values from show --json."))?;
        if jobs.iter().ne(expected.iter().map(|job| &job.id)) {
            return Err(Failure::refused("Name the exact runs in --expect, in the same order."));
        }
        Ok(Action::GuardedSet { expected, change })
    } else {
        Ok(Action::Set { jobs, change })
    }
}

pub fn move_jobs(mut args: Args) -> Result<Action, Failure> {
    let places = [
        args.flag("--first").then_some(Place::First),
        args.flag("--last").then_some(Place::Last),
        args.value("--before")?.map(job).transpose()?.map(Place::Before),
        args.value("--after")?.map(job).transpose()?.map(Place::After),
    ];
    let mut places = places.into_iter().flatten();
    let (Some(place), None) = (places.next(), places.next()) else {
        return Err(Failure::refused("Choose one place: --first, --last, --before JOB or --after JOB."));
    };
    let machine = machine(&mut args)?;
    let priority = priority(&mut args)?;
    Ok(Action::Move { jobs: args.jobs(true)?, place, priority, expected: None, machine })
}

pub fn stop(mut args: Args) -> Result<Action, Failure> {
    let note = args.value("--note")?;
    let keep = !args.flag("--kill");
    let waiting_only = args.flag("--waiting-only");
    let mine = args.flag("--mine");
    let jobs = args.jobs(!mine)?;
    if mine && !jobs.is_empty() {
        return Err(Failure::refused("Name jobs or use --mine to stop every job of your project."));
    }
    Ok(Action::Stop { jobs, mine, waiting_only, keep, note })
}

fn priority(args: &mut Args) -> Result<Option<Priority>, Failure> {
    Ok(match args.value("--priority")?.as_deref() {
        None => None,
        Some("cutoff") => Some(Priority::Cutoff),
        Some("high") => Some(Priority::High),
        Some("medium") => Some(Priority::Medium),
        Some("low") => Some(Priority::Low),
        _ => return Err(Failure::refused("--priority takes cutoff, high, medium or low.")),
    })
}

fn changes(args: &mut Args) -> Result<Changes, Failure> {
    let priority = priority(args)?;
    let gpu = match args.value("--gpu")?.as_deref() {
        None => None,
        Some("auto") => Some(Choice::Auto),
        Some("on") => Some(Choice::Fixed(Gpu::On)),
        Some("off") => Some(Choice::Fixed(Gpu::Off)),
        _ => return Err(Failure::refused("--gpu takes auto, on or off.")),
    };
    Ok(Changes {
        priority,
        gpu,
        cores: amount(args, "--cores")?,
        memory: amount(args, "--memory")?,
        machine: machine(args)?,
        retries: args.number("--retries")?,
        keep_model: args.switch("--keep-model"),
    })
}

fn amount(args: &mut Args, name: &str) -> Result<Option<Choice<u32>>, Failure> {
    match args.value(name)?.as_deref() {
        None => Ok(None),
        Some("auto") => Ok(Some(Choice::Auto)),
        Some(value) => value
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .map(|n| Some(Choice::Fixed(n)))
            .ok_or_else(|| Failure::refused(format!("{name} needs a positive whole number or auto."))),
    }
}

fn machine(args: &mut Args) -> Result<Option<Choice<String>>, Failure> {
    Ok(args.value("--machine")?.map(|name| if name == "auto" { Choice::Auto } else { Choice::Fixed(name) }))
}

pub fn submit(runner: &Runner, args: Args) -> Result<Output, Failure> {
    let submit = submission(&runner.context.project, args)?;
    // Older engines silently ignore new fields, including target computers and request IDs.
    let needs_python = submit.python.is_some() || submit.request_id.is_some();
    if submit.experiment.is_some() || needs_python {
        let state = runner.state()?;
        if submit.experiment.is_some() && state.experiment_version != 1 {
            return Err(Failure::refused("This engine does not support experiment numbers. Nothing was submitted."));
        }
        if needs_python && state.python_version != 1 {
            return Err(Failure::refused(
                "This engine does not support Python jobs or request IDs. Nothing was submitted.",
            ));
        }
    }
    runner.work(Action::Submit(submit))
}

pub(crate) fn submission(root: &str, mut args: Args) -> Result<Submit, Failure> {
    let change = changes(&mut args)?;
    let name = args.value("--name")?;
    let mut project = args.value("--project")?;
    let experiment = crate::experiments::submission(root, &mut args, &mut project, change.machine.is_some())?;
    let study = args.value("--study")?;
    let request_id = args.value("--request-id")?;
    let again = args.flag("--again");
    let tell = match args.value("--tell")?.as_deref() {
        None | Some("end") => Tell::End,
        Some("first") => Tell::First,
        Some("each") => Tell::Each,
        _ => return Err(Failure::refused("--tell takes end, first or each.")),
    };
    let runs = args.value("--runs")?.map(absolute).transpose()?;
    let mut each = Vec::new();
    while let Some(word) = args.value("--each")? {
        let (key, values) = param(&word)?;
        let values: Vec<String> = values.split(',').map(|value| value.trim().to_owned()).collect();
        if values.iter().any(String::is_empty) {
            return Err(Failure::refused("Give a value on each side of a comma in --each."));
        }
        each.push((key, values));
    }
    let python = python_flags(&mut args)?;
    let (files, params) = inputs(args)?;
    let mut submit = Submit {
        experiment: experiment.map(Box::new),
        python,
        request_id,
        files,
        params,
        each,
        runs,
        name,
        project,
        study,
        tell,
        again,
        change,
    };
    submit.python = submit.python_options().map_err(Failure::refused)?.map(Box::new);
    Ok(submit)
}

fn python_flags(args: &mut Args) -> Result<Option<Box<PythonJob>>, Failure> {
    let environment = args.value("--python")?;
    let mut job = PythonJob::default();
    if let Some(packages) = args.value("--requires")? {
        job.requires = packages.split(',').map(|name| name.trim().to_owned()).collect();
    }
    while let Some(file) = args.value("--input")? {
        job.inputs.push(file);
    }
    while let Some(pattern) = args.value("--output")? {
        job.outputs.push(pattern);
    }
    if let Some(name) = environment {
        job.environment = name;
    } else if job.requires.is_empty() && job.inputs.is_empty() && job.outputs.is_empty() {
        return Ok(None);
    }
    Ok(Some(Box::new(job)))
}

pub fn measure(mut args: Args) -> Result<Action, Failure> {
    if let Some(unknowns) = args.number("--unknowns")? {
        if unknowns == 0 {
            return Err(Failure::refused("--unknowns needs a positive number."));
        }
        let kind = match args.required("--kind")?.as_str() {
            "sweep" => ModelKind::Sweep,
            "eigen" => ModelKind::Eigen,
            "load" => ModelKind::Load,
            _ => return Err(Failure::refused("--kind takes sweep, eigen or load.")),
        };
        args.done()?;
        return Ok(Action::Measure(Measure::Unknowns { unknowns, kind }));
    }
    let study = args.value("--study")?;
    let (files, params) = inputs(args)?;
    let [file] = files.try_into().map_err(|_| Failure::refused("Measure one script or model at a time."))?;
    if is_script(&file) {
        return Err(Failure::refused("Measure accepts only COMSOL files. Use submit for a Python script."));
    }
    Ok(Action::Measure(Measure::File { file, params, study }))
}

fn inputs(mut args: Args) -> Result<(Vec<String>, Vec<Param>), Failure> {
    let mut files = Vec::new();
    let mut params = Vec::new();
    while let Some(word) = args.word() {
        if word.contains('=') {
            params.push(param(&word)?);
        } else {
            files.push(absolute(word)?);
        }
    }
    args.done()?;
    if files.is_empty() {
        return Err(Failure::refused("Name a script or a model file."));
    }
    Ok((files, params))
}

fn param(word: &str) -> Result<Param, Failure> {
    let pair = word.split_once('=').map(|(key, value)| (key.trim(), value.trim()));
    match pair {
        Some((key, value)) if !key.is_empty() && !value.is_empty() => Ok((key.into(), value.into())),
        _ => Err(Failure::refused(format!("Write \"{word}\" as name=value."))),
    }
}
