//! Read history a page at a time. Import file paths belong to the caller, never to the engine.

use crate::shared::{Args, Failure, Output, Runner};
use comsolq_pages::queue::{Memory, QueueIntent, SPANS};
use comsolq_shared::queue::{Request, Timeline};
use comsolq_shared::{Answer, State};
use std::fs;

pub fn timeline(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    match args.command().as_deref() {
        Some("import") => {
            let source = args.required("--source")?;
            let file = args.word().ok_or_else(|| Failure::refused("Name a timeline file to import."))?;
            args.done()?;
            let input = fs::read_to_string(&file).map_err(|e| Failure::refused(format!("Cannot read {file}. {e}")))?;
            let timeline = serde_json::from_str(input.trim_start_matches('\u{feff}'))
                .map_err(|e| Failure::refused(format!("Invalid timeline in {file}. {e}")))?;
            runner.change(Request::ImportTimeline { source, timeline }).map(Output::success)
        }
        Some(_) => Err(Failure::refused("Use comsolq timeline or comsolq timeline import FILE --source LABEL.")),
        None if args.flag("--slots") => slots(runner, args),
        None => {
            args.done()?;
            let timeline = export(runner, Timeline::default())?;
            let text = if runner.json {
                serde_json::to_string(&timeline).map_err(|e| Failure::refused(e.to_string()))?
            } else {
                let history = Memory::default().view(&State { timeline, ..State::default() }).timeline;
                let mut lines = vec![history.title];
                for track in history.tracks {
                    lines.push(track.name);
                    lines.extend(track.runs.into_iter().map(|run| format!("  {}", run.about)));
                }
                lines.join("\n")
            };
            Ok(Output::success(text))
        }
    }
}

fn fraction(args: &mut Args, name: &str) -> Result<Option<f64>, Failure> {
    args.value(name)?
        .map(|value| {
            value
                .parse::<f64>()
                .ok()
                .filter(|at| (0.0..=1.0).contains(at))
                .ok_or_else(|| Failure::refused(format!("{name} takes a fraction from 0 to 1.")))
        })
        .transpose()
}

fn slots(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    if !runner.json {
        return Err(Failure::refused("Use comsolq timeline --slots --json for the queue view."));
    }
    let minutes = args.number::<u32>("--span")?.unwrap_or(0);
    if !SPANS.iter().any(|&(value, _)| value == minutes) {
        let choices = SPANS.map(|(value, _)| value.to_string()).join(", ");
        return Err(Failure::refused(format!("--span takes minutes from this list: {choices}.")));
    }
    let mut focus = Vec::new();
    while let Some(at) = fraction(&mut args, "--focus")? {
        focus.push(at);
    }
    let steps = args.number::<i32>("--zoom")?.unwrap_or(0);
    let anchor = fraction(&mut args, "--at")?;
    if anchor.is_some() && steps == 0 {
        return Err(Failure::refused("Use --at with a nonzero --zoom step count."));
    }
    let pan = match (args.flag("--earlier"), args.flag("--later")) {
        (true, true) => return Err(Failure::refused("Choose --earlier or --later.")),
        (false, false) => None,
        (_, forward) => Some(forward),
    };
    args.done()?;

    let mut state = runner.state()?;
    if state.timeline.total > state.timeline.runs.len() as u64 {
        state.timeline = export(runner, state.timeline)?;
    }
    let mut memory = Memory::default();
    memory.act(QueueIntent::Span { minutes }, &state);
    let mut view = memory.view(&state);
    // Each action operates on the range drawn by the previous view.
    for at in focus {
        memory.act(QueueIntent::Focus { at }, &state);
        view = memory.view(&state);
    }
    let inward = steps > 0;
    for _ in 0..steps.unsigned_abs() {
        if (inward && !view.schedule.can_zoom_in) || (!inward && !view.schedule.can_zoom_out) {
            break;
        }
        let at = anchor.unwrap_or(view.schedule.zoom_at);
        memory.act(QueueIntent::Zoom { at, inward }, &state);
        view = memory.view(&state);
    }
    if let Some(forward) = pan {
        memory.act(QueueIntent::Pan { forward }, &state);
        view = memory.view(&state);
    }
    let data = serde_json::to_string(&view).map_err(|e| Failure::refused(e.to_string()))?;
    Ok(Output::success(data))
}

fn export(runner: &Runner, mut history: Timeline) -> Result<Timeline, Failure> {
    loop {
        let offset = history.runs.len() as u64;
        let Answer::Report(report) = runner.ask(Request::Timeline { offset })? else {
            return Err(Failure::refused("The engine did not return run history."));
        };
        if report.code != 0 {
            return Err(Failure::refused(report.message));
        }
        let page: Timeline = serde_json::from_value(report.data)
            .map_err(|e| Failure::refused(format!("Invalid run history from the engine. {e}")))?;
        // An insertion between requests shifts the offsets. Never write a partial export.
        if offset > 0 && history.total != page.total {
            return Err(Failure::refused("Run history changed during export. Run the command again."));
        }
        history.total = page.total;
        if offset + page.runs.len() as u64 > history.total || (page.runs.is_empty() && offset < history.total) {
            return Err(Failure::refused("The engine returned an incomplete timeline."));
        }
        history.runs.extend(page.runs);
        if history.runs.len() as u64 == history.total {
            return Ok(history);
        }
    }
}
