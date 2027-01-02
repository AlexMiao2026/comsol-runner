//! Read history a page at a time. Import file paths belong to the caller, never to the engine.

use crate::shared::{Args, Failure, Output, Runner};
use comsolq_pages::queue::{LaneHeight, Memory, QueueIntent, SPANS};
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
        None if args.flag("--slots") => {
            if !runner.json {
                return Err(Failure::refused("Use comsolq timeline --slots --json for the queue view."));
            }
            slots(args, || {
                let mut state = runner.state()?;
                if state.timeline.total > state.timeline.runs.len() as u64 {
                    state.timeline = export(runner, state.timeline)?;
                }
                Ok(state)
            })
        }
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

fn slots(mut args: Args, load: impl FnOnce() -> Result<State, Failure>) -> Result<Output, Failure> {
    let compress_idle = args.flag("--compress-idle");
    let minutes = args.number::<u32>("--span")?.unwrap_or(0);
    let mut spans = SPANS.to_vec();
    spans.extend([(0, "All"), (1, "1 min"), (5, "5 min"), (30, "30 min"), (120, "2 hours"), (480, "8 hours")]);
    spans.sort_unstable_by_key(|s| s.0);
    if !spans.iter().any(|&(value, _)| value == minutes) {
        let choices = spans.iter().map(|(value, _)| value.to_string()).collect::<Vec<_>>().join(", ");
        return Err(Failure::refused(format!("--span takes minutes from this list: {choices}.")));
    }
    let mut focus = Vec::new();
    while let Some(at) = fraction(&mut args, "--focus")? {
        focus.push(at);
    }
    let mut heights = Vec::new();
    while let Some(value) = args.value("--lane-height")? {
        let invalid = || Failure::refused("Use --lane-height ID=PIXELS with a positive whole number.");
        let (machine, height) = value.rsplit_once('=').filter(|(id, _)| !id.trim().is_empty()).ok_or_else(invalid)?;
        let pixels = height.parse::<u32>().ok().filter(|pixels| *pixels > 0).ok_or_else(invalid)?;
        heights.push(LaneHeight { machine: machine.into(), pixels });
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

    let state = load()?;
    let mut memory = Memory::default();
    memory.act(QueueIntent::ShowRam { enabled: true }, &state);
    memory.act(QueueIntent::Span { minutes }, &state);
    memory.act(QueueIntent::CompressIdle { enabled: compress_idle }, &state);
    memory.act(QueueIntent::ResizeLanes { heights: heights.clone() }, &state);
    let mut view = memory.view(&state);
    for height in heights {
        if !view.schedule.lanes.iter().any(|lane| lane.id == height.machine) {
            return Err(Failure::refused(format!("No timeline lane has the ID \"{}\".", height.machine)));
        }
    }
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
    view.spans = spans.into_iter().map(|(minutes, name)| memory.span_choice(minutes, name)).collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn args(options: &str) -> Args {
        Args::new(options.split_whitespace().map(String::from).collect())
    }

    #[test]
    fn slots_accept_an_hour_and_compression_and_keep_plain_history_linear() {
        let history = || {
            let timeline = serde_json::from_value(json!({
                "total": 1, "runs": [{
                    "source": "", "id": "J1", "name": "Fan", "project": "fan-noise",
                    "machine": "win", "machineName": "Desktop", "cores": 2,
                    "startMs": 0, "endMs": 600000, "state": "done", "replay": true
                }]
            }))
            .unwrap();
            Ok(State { now: 1200.0, timeline, ..State::default() })
        };
        let read = |options: &str| {
            let output = slots(args(options), history).unwrap();
            serde_json::from_str::<Value>(&output.text).unwrap()
        };
        let linear = read("--span 60");
        let compact = read("--compress-idle --span 60");
        assert_eq!(linear["schedule"]["compressIdle"], false);
        assert_eq!(linear["schedule"]["gaps"], json!([]));
        let plain_width = linear["schedule"]["lanes"][0]["clips"][0]["width"].as_f64().unwrap();
        assert!((plain_width - 1.0 / 6.0).abs() < 1e-9);
        assert_eq!(compact["schedule"]["compressIdle"], true);
        assert_eq!(compact["schedule"]["gaps"][0]["label"], "// 10 min");
        assert_eq!(compact["schedule"], read("--compress-idle")["schedule"]);
        assert_eq!(compact["schedule"], read("--compress-idle --span 60 --earlier")["schedule"]);
        let lane = &compact["schedule"]["lanes"][0];
        assert_eq!(lane["minHeight"], 100);
        assert_eq!(lane["plotHeight"], 104);
        let id = lane["id"].as_str().unwrap();
        let resized = read(&format!("--compress-idle --span 60 --lane-height {id}=145"));
        let mut expected = compact.clone();
        expected["schedule"]["lanes"][0]["plotHeight"] = json!(145);
        assert_eq!(resized, expected);
        assert!(slots(args("--lane-height missing=100"), history).is_err());
        assert_eq!(lane["nextUp"], json!([]));
        assert_eq!(lane["progress"], json!([]));
        assert!((lane["clips"][0]["width"].as_f64().unwrap() - 60.0 / 61.0).abs() < 1e-9);
        assert_eq!(linear["timeline"], compact["timeline"]);
        let focused = read("--span 60 --compress-idle --focus 0.9 --zoom 1 --at 0.5 --earlier");
        assert_eq!(focused["schedule"]["live"], false);
        assert_eq!(focused["schedule"]["later"], true);
        assert_eq!(focused["schedule"]["showNow"], false);
        assert_eq!(focused["schedule"]["clock"], compact["schedule"]["clock"]);
        let end = focused["schedule"]["marks"].as_array().unwrap().last().unwrap();
        assert_eq!(end["at"], 1.0);
        assert!(focused["schedule"]["range"].as_str().unwrap().ends_with(end["text"].as_str().unwrap()));
    }

    #[test]
    fn invalid_slot_options_fail_before_loading_history() {
        for options in [
            "--span 61",
            "--compress-idle --compress-idle",
            "--focus 1.1",
            "--earlier --later",
            "--lane-height win",
            "--lane-height win=0",
            "--lane-height =123",
            "--lane-height win=1.5",
        ] {
            assert!(slots(args(options), || panic!("should not contact the queue")).is_err());
        }
    }
}
