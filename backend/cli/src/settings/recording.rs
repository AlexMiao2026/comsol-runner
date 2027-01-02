use crate::shared::{Args, Failure, Output, Runner};
use comsolq_pages::settings::Memory;
use comsolq_shared::settings::{Recording, Request};

pub fn recording(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let (on, off) = (args.flag("--on"), args.flag("--off"));
    let interval = args.number::<u8>("--interval")?;
    let target = args.value("--machine")?;
    args.done()?;
    if on && off {
        return Err(Failure::refused("Choose --on or --off."));
    }
    let state = runner.state()?;
    let selected = target.as_deref().map(|name| super::named(&state, name)).transpose()?;
    if on || off || interval.is_some() {
        let machine = selected.ok_or_else(|| Failure::refused("Choose --machine NAME to change memory recording."))?;
        let recording = Recording {
            enabled: if on || off { on } else { machine.recording.enabled },
            interval: interval.unwrap_or(machine.recording.interval),
        }
        .validate()
        .map_err(Failure::refused)?;
        if runner.context.dry_run {
            let status = if recording.enabled { "on" } else { "off" };
            return Ok(Output::success(if runner.json {
                serde_json::json!({"machine":machine.id, "recording":recording, "dryRun":true}).to_string()
            } else {
                format!(
                    "Preview. Recording {status} on {}, sample interval {} seconds.",
                    machine.name, recording.interval
                )
            }));
        }
        return runner.change(Request::Record { machine: machine.id.clone(), recording }).map(Output::success);
    }
    let include = |id: &str| selected.is_none_or(|m| m.id == id);
    if runner.json {
        use std::collections::BTreeMap;
        let machines = state.machines.iter().filter(|m| include(&m.id));
        let current: BTreeMap<_, _> = machines.clone().map(|m| (&m.id, m.ram)).collect();
        let commit: BTreeMap<_, _> = machines.clone().map(|m| (&m.id, m.commit)).collect();
        let recording: BTreeMap<_, _> = machines.map(|m| (&m.id, m.recording)).collect();
        let history: BTreeMap<_, _> = state.memory_history.iter().filter(|(id, _)| include(id)).collect();
        return Ok(Output::success(
            serde_json::json!({
                "commit": commit, "recording": recording, "now": state.now, "current": current,
                "memoryHistory": history
            })
            .to_string(),
        ));
    }
    let view = Memory::default().view(&state);
    let lines: Vec<_> = view
        .cards
        .iter()
        .filter(|c| include(&c.id))
        .map(|c| format!("{} · {} · {}", c.name, c.resources.recording_summary, c.ram.about))
        .collect();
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
        let mut example: serde_json::Value =
            serde_json::from_str(include_str!("../../../pages/example/afternoon.json")).unwrap();
        let mut state: State = serde_json::from_value(example["state"].take()).unwrap();
        state.machines[0].recording = Recording { enabled: false, interval: 10 };
        for _ in 0..3 {
            let mut stream = listener.accept().unwrap();
            assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Action::State);
            stream.send(&Answer::State(Box::new(state.clone()))).unwrap();
        }
        let mut stream = listener.accept().unwrap();
        let expected = Request::Record { machine: "win".into(), recording: Recording { enabled: true, interval: 10 } };
        assert_eq!(stream.receive::<Call>().unwrap().unwrap().request, Action::Settings(expected));
        stream.send(&Answer::done("Recording.", Some(18))).unwrap();
    });
    let get = |runner: &Runner, line: &str| {
        let args = Args::new(line.split_whitespace().map(Into::into).collect());
        serde_json::from_str::<serde_json::Value>(&recording(runner, args).unwrap().text).unwrap()
    };
    assert_eq!(get(&runner, "")["recording"]["win"]["interval"], 10);
    runner.context.dry_run = true;
    let preview = get(&runner, "--machine Windows --interval 2");
    assert_eq!(preview["dryRun"], true);
    assert_eq!(preview["recording"]["enabled"], false);
    assert_eq!(preview["recording"]["interval"], 2);
    runner.context.dry_run = false;
    assert_eq!(get(&runner, "--machine win --on")["undo"], 18);
    engine.join().unwrap();
    for file in ["engine.sock", "engine.lock"] {
        fs::remove_file(home.join(file)).unwrap();
    }
    fs::remove_dir(home).unwrap();
}
