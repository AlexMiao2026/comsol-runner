use super::{Action, Answer, Change, Command, MachineField, Memory, Next, Request, SettingsIntent, State};
use crate::example::Example;
use SettingsIntent::*;
use comsolq_shared::work::{Context, Report};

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
    assert_eq!(memory.view(&state).cards[0].gauges[0].value, 15);
    let remove = ask(&mut memory, Remove { machine: remote.clone() });
    assert_eq!(command(&remove), &Command::Remove { machine: remote });
    assert!(!memory.answered(&remove, &Answer::refused("Jobs are still running.")));
    assert!(memory.view(&state).cards.iter().all(|card| card.busy.is_empty()));
}
