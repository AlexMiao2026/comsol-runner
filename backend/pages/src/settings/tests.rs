use super::{Action, Answer, Change, Command, MachineField, Memory, Next, Request, SettingsIntent, State};
use crate::example::Example;
use crate::shared::Tone;
use SettingsIntent::*;
use comsolq_shared::settings::{self, HelperState};
use comsolq_shared::work::{Context, Report};

#[test]
fn code_settings_follow_queue_support_and_send_owner_actions() {
    let mut memory = Memory::default();
    let mut state = Example::load().state;
    state.experiment_version = 0;
    assert!(memory.view(&state).codes.is_none());
    state.experiment_version = 1;
    let id = state.machines[0].id.clone();
    state.project_codes = [("FN".into(), "fan-noise".into())].into();
    state.machine_codes.insert(id.clone(), "W".into());
    let view = memory.view(&state);
    assert_eq!(view.codes.unwrap().projects, [super::ProjectCode { name: "fan-noise".into(), code: "FN".into() }]);
    assert_eq!(view.cards[0].code.as_deref(), Some("W"));
    for (intent, expected) in [
        (
            RegisterProject { name: " snap-clip ".into(), code: " SC ".into() },
            Action::RegisterProject { name: "snap-clip".into(), code: "SC".into() },
        ),
        (MachineCode { machine: id.clone(), code: " W2 ".into() }, Action::MachineCode { id, code: "W2".into() }),
    ] {
        let Request::Work(work) = ask(&mut memory, intent) else { panic!() };
        assert_eq!(work.context, Context::owner());
        assert_eq!(work.action, expected);
    }
}

#[test]
fn typed_budget_exceeds_the_slider_and_thresholds_have_separate_commands() {
    let mut page = Memory::default();
    let mut state = Example::load().state;
    state.machines[0].memory = 64;
    let machine = state.machines[0].id.clone();
    let card = page.view(&state).cards.remove(0);
    assert_eq!(card.bands.iter().map(|b| b.value).collect::<Vec<_>>(), [90, 95, 97]);
    for (limit, value, expected) in [
        (super::Limit::MemoryHold, 89, Change { memory_hold_percent: Some(89), ..Default::default() }),
        (super::Limit::MemoryFreeze, 94, Change { memory_freeze_percent: Some(94), ..Default::default() }),
        (super::Limit::MemoryStop, 99, Change { memory_stop_percent: Some(99), ..Default::default() }),
        (super::Limit::Memory, 70, Change { memory_limit: Some(70), ..Default::default() }),
    ] {
        let request = ask(&mut page, Limit { machine: machine.clone(), limit, value });
        assert_eq!(request, settings::Request::Change { machine: machine.clone(), change: expected }.into());
    }
    let gauge = page.view(&state).cards.remove(0).budget_gauge;
    assert_eq!((gauge.value, gauge.slider_value, gauge.most), (70, 64, 64));
    assert!(gauge.input_max >= 70);
}

#[test]
fn budget_summary_counts_each_booking_on_its_machine_until_confirmed_exit() {
    use comsolq_shared::queue::{InUse, JobState};
    let mut state = Example::load().state;
    state.jobs.truncate(4);
    let machine = &mut state.machines[0];
    machine.memory_limit = 70;
    for (job, (memory, used)) in state.jobs.iter_mut().zip([(8, 9.), (12, 6.), (60, 1.), (20, 2.)]) {
        job.state = JobState::Running;
        job.machine = Some(machine.id.clone());
        job.memory = Some(memory);
        job.in_use = Some(InUse { cores: 1., memory: used, commit: Some(40.) });
    }
    state.jobs[0].paused = true;
    state.jobs[1].state = JobState::Stopping;
    state.jobs[2].machine = Some("elsewhere".into());
    state.jobs[3].state = JobState::Done;
    let card = |state: &State| Memory::default().view(state).cards.remove(0);
    assert_eq!(card(&state).budget_summary, "20 of 70 GB booked");
    assert_eq!(card(&state).remaining, "50 GB available to book");
    state.machines[0].memory_limit = 16;
    assert_eq!(card(&state).remaining, "0 GB available to book");
    state.jobs[1].state = JobState::Stopped;
    state.machines[0].probe_memory = Some(4);
    assert_eq!(card(&state).remaining, "4 GB available to book");
}

#[test]
fn memory_recording_uses_engine_preferences_and_disconnected_readings_are_empty() {
    let mut page = Memory::default();
    let mut state = Example::load().state;
    state.machines[0].recording = settings::Recording { enabled: false, interval: 10 };
    state.machines[0].online = false;
    let view = page.view(&state);
    assert_eq!(view.intervals, [2, 5, 10]);
    assert_eq!(view.cards[0].interval, 10);
    assert!(!view.cards[0].recording);
    assert_eq!(view.cards[0].ram.usage, "No data");
    assert_eq!(view.cards[0].ram_fill, 0.);
    assert_eq!(view.cards[0].resources.cpu, "—");
    assert!(
        [&view.cards[0].core_gauge, &view.cards[0].stop_gauge]
            .iter()
            .all(|g| g.ours_text == "Jobs —" && g.others == 0.)
    );
    assert_eq!(
        page.act(Record { machine: "win".into(), enabled: true, interval: 2 }),
        Next::Ask(
            settings::Request::Record {
                machine: "win".into(),
                recording: settings::Recording { enabled: true, interval: 2 }
            }
            .into()
        )
    );
}

#[test]
fn live_readings_expire_independently_and_zero_is_a_measurement() {
    use settings::{GpuCard, Pressure, Ram, Utilization};
    let mut state = Example::load().state;
    state.now = 100.;
    let machine = &mut state.machines[0];
    machine.online = true;
    machine.gpu = Some(GpuCard { name: "GPU".into(), memory: 8 });
    machine.cpu_load = Some(Utilization { at_ms: 100_000, percent: 37.5 });
    machine.gpu_load = Some(Utilization { at_ms: 96_000, percent: 0. });
    machine.ram = Some(Ram { at_ms: 100_000, used_mb: 768, total_mb: 1024, pressure: Pressure::Hold });
    let card = |state: &State| Memory::default().view(state).cards.remove(0);
    let fresh = card(&state);
    assert_eq!(fresh.resources.cpu, "38%");
    assert_eq!(fresh.resources.cpu_fill, 0.375);
    assert_eq!(fresh.resources.gpu.as_deref(), Some("0%"));
    assert_eq!(fresh.ram.pressure, "High");
    assert_eq!(fresh.ram_fill, 0.75);
    state.now += 11.;
    assert_eq!(card(&state).resources.gpu.as_deref(), Some("—"));
    assert_eq!(card(&state).resources.cpu, "38%");
    state.now += 4.;
    let stale = card(&state);
    assert_eq!(stale.resources.cpu, "—");
    assert_eq!(stale.resources.cpu_fill, 0.);
    assert_eq!(stale.ram.usage, "No data");
    assert_eq!(stale.ram_fill, 0.);
    assert!([&stale.core_gauge, &stale.stop_gauge].iter().all(|g| g.ours == 0. && g.others == 0.));
    state.machines[0].gpu = None;
    assert!(card(&state).resources.gpu.is_none());
}

#[test]
fn only_registered_helpers_offer_controls_and_stops_do_not_change_pause_preferences() {
    use HelperState::*;
    let mut state = Example::load().state;
    let mut memory = Memory::default();
    let local = memory.view(&state).cards.into_iter().find(|card| !card.can_remove).unwrap();
    assert!(local.helper.is_none());
    let index = state.machines.iter().position(|machine| machine.address.is_some()).unwrap();
    let id = state.machines[index].id.clone();
    for (helper, online, label, connect, enabled, tone) in [
        (None, true, "Stop helper", false, true, Tone::Warn),
        (None, false, "Reconnect", true, true, Tone::Bad),
        (Some(Draining), true, "Cancel stop", true, true, Tone::Plain),
        (Some(Closing), true, "Stopping…", false, false, Tone::Plain),
        (Some(Stopped), false, "Reconnect", true, true, Tone::Plain),
        (Some(Connecting), false, "Connecting…", true, false, Tone::Plain),
        (Some(Failed), false, "Reconnect", true, true, Tone::Warn),
    ] {
        let machine = &mut state.machines[index];
        machine.paused = true;
        machine.helper = helper;
        machine.online = online;
        let closed = machine.closed(state.now);
        let card = memory.view(&state).cards.remove(index);
        assert!(!card.takes_jobs);
        assert!(card.status.text.starts_with(&closed));
        assert_eq!(card.status.tone, tone);
        let control = card.helper.unwrap();
        assert_eq!((control.label.as_str(), control.connect, control.enabled), (label, connect, enabled));
        assert!(!control.hint.is_empty());
        if enabled {
            let request = ask(&mut memory, Helper { machine: id.clone(), connect });
            assert_eq!(request, Request::Settings(settings::Request::Helper { machine: id.clone(), connect }));
        }
    }
    state.via_helper = true;
    assert!(memory.view(&state).cards.iter().all(|card| card.helper.is_none()));
}

fn ask(memory: &mut Memory, intent: SettingsIntent) -> Request {
    let Next::Ask(request) = memory.act(intent) else { panic!("expected a request") };
    request
}

fn command(request: &Request) -> &Command {
    let Request::Work(work) = request else { panic!() };
    assert_eq!(work.context, Context::owner());
    let Action::Machine(command) = &work.action else { panic!() };
    command
}

fn done() -> Answer {
    let report = Report { code: 0, message: "Changed.".into(), data: serde_json::json!({}), undo: Some(4) };
    Answer::Report(Box::new(report))
}

#[test]
fn edit_one_setting_at_a_time_and_keep_the_machine_id() {
    let state = Example::load().state;
    let mut memory = Memory::default();
    let view = memory.view(&state);
    let local = view.cards.iter().find(|card| !card.can_remove).unwrap();
    assert!(local.connection.iter().all(|field| field.field != Some(MachineField::Address)));
    let card = view.cards.iter().find(|card| card.can_remove).unwrap();
    assert_eq!(card.connection.len(), 4);
    for setting in &card.connection {
        let field = setting.field.unwrap();
        let edit = ask(&mut memory, Edit { machine: card.id.clone(), field, value: "  new value  ".into() });
        let Command::Edit { machine, name, address, comsol, folder, limits } = command(&edit) else { panic!() };
        assert_eq!(machine, &card.id);
        assert_eq!(limits, &Change::default());
        for (key, value) in [
            (MachineField::Name, name),
            (MachineField::Address, address),
            (MachineField::Comsol, comsol),
            (MachineField::Folder, folder),
        ] {
            assert_eq!(value.as_deref(), (key == field).then_some("new value"));
        }
        assert!(!memory.answered(&edit, &done()));
    }
}

#[test]
fn failed_connections_keep_the_form_and_success_closes_it() {
    let state = State::default();
    let mut memory = Memory::default();
    memory.act(Adding { open: true });
    assert!(!memory.view(&state).add.unwrap().connecting);
    let intent = Add { name: " Lab PC ".into(), address: " lab ".into() };
    let add = ask(&mut memory, intent.clone());
    assert_eq!(
        command(&add),
        &Command::Add { name: "Lab PC".into(), address: "lab".into(), limits: Change::default() }
    );
    assert!(memory.view(&state).add.unwrap().connecting);
    assert_eq!(memory.act(intent.clone()), Next::Draw);
    assert!(!memory.answered(&add, &Answer::refused("Unreachable.")));
    assert!(!memory.view(&state).add.unwrap().connecting);
    let again = ask(&mut memory, intent);
    assert!(!memory.answered(&again, &done()));
    assert!(memory.view(&state).add.is_none());
    memory.act(Adding { open: true });
    memory.act(Adding { open: false });
    assert!(memory.view(&state).add.is_none());
}

#[test]
fn late_answers_do_not_reset_a_different_card_or_drag() {
    let state = Example::load().state;
    let mut memory = Memory::default();
    let remote = memory.view(&state).cards.into_iter().find(|card| card.can_remove).unwrap().id;
    let check = ask(&mut memory, Check { machine: remote.clone() });
    assert_eq!(command(&check), &Command::Check { machine: remote.clone() });
    let limit = ask(&mut memory, Limit { machine: "win".into(), limit: super::Limit::Cores, value: 10 });
    memory.act(Drag { machine: "win".into(), limit: super::Limit::Cores, value: 15 });
    memory.answered(&limit, &Answer::refused("Could not change the limit."));
    let view = memory.view(&state);
    assert_eq!(view.cards.iter().find(|card| card.id == remote).unwrap().busy, "Checking…");
    assert!(!memory.answered(&check, &done()));
    assert_eq!(memory.view(&state).cards[0].core_gauge.value, 15);
    let remove = ask(&mut memory, Remove { machine: remote.clone() });
    assert_eq!(command(&remove), &Command::Remove { machine: remote });
    assert!(!memory.answered(&remove, &Answer::refused("Jobs are still running.")));
    assert!(memory.view(&state).cards.iter().all(|card| card.busy.is_empty()));
}
