use crate::shared::{Args, Failure, Output, Runner};
use comsolq_pages::settings::Memory;
use comsolq_shared::settings::{Recording, Request};

pub fn recording(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let (on, off) = (args.flag("--on"), args.flag("--off"));
    let interval = args.number::<u8>("--interval")?;
    args.done()?;
    if on && off {
        return Err(Failure::refused("Choose --on or --off."));
    }
    let state = runner.state()?;
    if on || off || interval.is_some() {
        let recording = Recording {
            enabled: if on || off { on } else { state.recording.enabled },
            interval: interval.unwrap_or(state.recording.interval),
        }
        .validate()
        .map_err(Failure::refused)?;
        if runner.context.dry_run {
            let status = if recording.enabled { "on" } else { "off" };
            return Ok(Output::success(if runner.json {
                serde_json::json!({"recording":recording, "dryRun":true}).to_string()
            } else {
                format!("Preview. Recording {status}, sample interval {} seconds.", recording.interval)
            }));
        }
        return runner.change(Request::Record { recording }).map(Output::success);
    }
    if runner.json {
        let current: std::collections::BTreeMap<_, _> = state.machines.iter().map(|m| (&m.id, m.ram)).collect();
        let commit: std::collections::BTreeMap<_, _> = state.machines.iter().map(|m| (&m.id, m.commit)).collect();
        return Ok(Output::success(
            serde_json::json!({
                "commit": commit, "recording": state.recording, "now": state.now, "current": current,
                "memoryHistory": state.memory_history
            })
            .to_string(),
        ));
    }
    let view = Memory::default().view(&state);
    let mut lines = vec![view.summary];
    lines.extend(view.cards.iter().map(|c| format!("{} · {}", c.name, c.ram.about)));
    Ok(Output::success(lines.join("\n")))
}

#[cfg(test)]
#[test]
fn recording_preview_is_read_only_and_changes_preserve_the_other_preference() {
    use comsolq_shared::{Answer, Call, Request as Action, State, connection::Listener};
    use std::{env, fs, thread};
    let home = env::temp_dir().join(format!("cq-{}-record", std::process::id()));
    fs::create_dir(&home).unwrap();
    let mut runner = Runner::new(&mut Args::new(vec![]), &[], true).unwrap();
    runner.home = home.clone();
    let listener = Listener::bind(&home).unwrap();
    let engine = thread::spawn(move || {
        let state = State { recording: Recording { enabled: false, interval: 10 }, ..State::default() };
        for _ in 0..3 {
            let mut stream = listener.accept().unwrap();
            assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Action::State);
            stream.send(&Answer::State(Box::new(state.clone()))).unwrap();
        }
        let mut stream = listener.accept().unwrap();
        let expected = Request::Record { recording: Recording { enabled: true, interval: 10 } };
        assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Action::Settings(expected));
        stream.send(&Answer::done("Recording.", Some(18))).unwrap();
    });
    let get = |runner: &Runner, line: &str| {
        let args = Args::new(line.split_whitespace().map(Into::into).collect());
        serde_json::from_str::<serde_json::Value>(&recording(runner, args).unwrap().text).unwrap()
    };
    assert_eq!(get(&runner, "")["recording"]["interval"], 10);
    runner.context.dry_run = true;
    let preview = get(&runner, "--interval 2");
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["recording"]["enabled"], false);
    assert_eq!(preview["recording"]["interval"], 2);
    runner.context.dry_run = false;
    assert_eq!(get(&runner, "--on")["undo"], 18);
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(home.join(file)).unwrap();
    }
    fs::remove_dir(home).unwrap();
}
