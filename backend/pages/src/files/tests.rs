use super::{Answer, FilesIntent, Folder, Inside, Memory, Next, Order, Request, State, files};
use FilesIntent::*;
use comsolq_shared::files::Sizes;
use comsolq_shared::work::{Action, Context, Report};
use serde_json::json;

fn example() -> State {
    let folder = |id: &str, project: &str, open| Folder {
        id: id.into(),
        name: "sample".into(),
        project: project.into(),
        agent: "cli".into(),
        path: id.into(),
        runs: 1,
        open,
        ended_at: 0.0,
        sizes: Sizes { original: 1.0, results: 2.0, ..Sizes::default() },
        unfetched: id == "J1",
    };
    State {
        folders: vec![
            folder("J1", "fan-noise", false),
            folder("J2", "snap-clip", false),
            folder("J3", "fan-noise", true),
        ],
        projects: vec!["fan-noise".into(), "snap-clip".into()],
        ..State::default()
    }
}

fn request(next: Next) -> Request {
    let Next::Ask(request) = next else { panic!("expected a request") };
    request
}

fn preview(memory: &mut Memory, state: &State) -> Request {
    memory.act(TickAll { picked: true }, state).unwrap();
    memory.act(Kind { order: Order::Results, picked: true }, state).unwrap();
    request(memory.act(Preview, state).unwrap())
}

fn report(files: &[&str]) -> Answer {
    Answer::Report(Box::new(Report {
        message: "A shortened list.".into(),
        data: json!({"dryRun":true,"preview":"token","files":files,"bytes":1024,"notes":["J1/results/a.csv was never fetched, kept."]}),
        code: 0,
        undo: None,
    }))
}

#[test]
fn only_ended_visible_folders_are_selected_and_uncollected_results_need_consent() {
    let state = example();
    let mut memory = Memory::default();
    assert!(memory.act(Tick { folder: "J3".into(), picked: true }, &state).is_err());
    assert!(memory.act(Preview, &state).is_err());
    let Request::Work(work) = preview(&mut memory, &state) else { panic!() };
    assert_eq!(work.context, Context { dry_run: true, ..Context::owner() });
    let Action::Clean { jobs, kinds, unfetched, preview: None, .. } = work.action else { panic!() };
    assert_eq!(jobs, ["J1", "J2"]);
    assert_eq!(kinds, [files::Kind::Results]);
    assert!(!unfetched);
    let view = memory.view(&state);
    assert!(view.cleaning.all_ticked && !view.cleaning.warning.is_empty());
    assert!(!view.unfinished[0].selectable && !view.unfinished[0].ticked);
    assert!(!view.rows[0].sizes[1].marked && view.rows[1].sizes[1].marked);
    assert!(!view.cleaning.kinds[2].enabled);
    memory.act(Unfetched { include: true }, &state).unwrap();
    assert!(memory.view(&state).rows[0].sizes[1].marked);
    let Request::Work(work) = request(memory.act(Preview, &state).unwrap()) else { panic!() };
    assert!(matches!(work.action, Action::Clean { unfetched: true, .. }));
    memory.act(Project { name: Some("fan-noise".into()) }, &state).unwrap();
    assert!(!memory.view(&state).cleaning.unfetched);
    let Request::Work(work) = request(memory.act(Preview, &state).unwrap()) else { panic!() };
    let Action::Clean { jobs, .. } = work.action else { panic!() };
    assert_eq!(jobs, ["J1"]);
    memory.act(Find { text: "no such folder".into() }, &state).unwrap();
    assert!(!memory.view(&state).cleaning.can_tick_all);
    assert!(memory.act(Preview, &state).is_err());
}

#[test]
fn deletion_needs_the_displayed_manifest_and_the_confirmation_is_spent_once() {
    let mut state = example();
    let mut memory = Memory::default();
    let read = preview(&mut memory, &state);
    assert!(memory.answered(&read, &report(&["J2/results/b.csv"])));
    let checked = memory.view(&state).cleaning.preview.unwrap();
    assert_eq!(checked.files, ["J2/results/b.csv"]);
    assert!(checked.notes[0].contains("kept"));
    assert!(checked.summary.contains("1 KB"));
    let intent = Delete { confirmation: checked.confirmation.unwrap() };
    assert!(memory.act(Delete { confirmation: "old".into() }, &state).is_err());
    let deletion = request(memory.act(intent.clone(), &state).unwrap());
    assert!(memory.act(intent, &state).is_err());
    let Request::Work(mut expected) = read else { panic!() };
    expected.context.dry_run = false;
    let Action::Clean { preview, .. } = &mut expected.action else { panic!() };
    *preview = Some("token".into());
    assert_eq!(deletion, Request::Work(expected));
    state.folders[1].sizes.results = 0.0;
    memory.refresh(&state);
    assert_eq!(memory.view(&state).cleaning.busy, "Deleting…");
    let done = Report { message: "Deleted.".into(), data: json!({}), code: 0, undo: Some(17) };
    assert!(!memory.answered(&deletion, &Answer::Report(Box::new(done))));
    assert!(memory.view(&state).cleaning.kinds.is_empty());
}

#[test]
fn a_manifest_without_a_server_token_cannot_be_confirmed() {
    let state = example();
    let mut memory = Memory::default();
    for token in [json!(null), json!("")] {
        let read = preview(&mut memory, &state);
        let Answer::Report(mut response) = report(&["J2/results/b.csv"]) else { panic!() };
        response.data["preview"] = token;
        assert!(memory.answered(&read, &Answer::Report(response)));
        let cleaning = memory.view(&state).cleaning;
        assert!(cleaning.preview.is_none() && !cleaning.error.is_empty());
        assert!(memory.act(Delete { confirmation: "1".into() }, &state).is_err());
    }
}

#[test]
fn stale_empty_and_failed_previews_cannot_delete_files() {
    let mut state = example();
    let mut memory = Memory::default();
    let read = preview(&mut memory, &state);
    memory.act(Tick { folder: "J2".into(), picked: false }, &state).unwrap();
    assert!(memory.answered(&read, &report(&["J2/results/b.csv"])));
    assert!(memory.view(&state).cleaning.preview.is_none());
    let read = request(memory.act(Preview, &state).unwrap());
    memory.answered(&read, &report(&[]));
    assert!(memory.view(&state).cleaning.preview.unwrap().confirmation.is_none());
    let read = request(memory.act(Preview, &state).unwrap());
    assert!(memory.answered(&read, &Answer::refused("The file changed.")));
    assert_eq!(memory.view(&state).cleaning.error, "The file changed.");
    let read = preview(&mut memory, &state);
    memory.answered(&read, &report(&["J2/results/b.csv"]));
    let stale = memory.view(&state).cleaning.preview.unwrap().confirmation.unwrap();
    state.folders[1].sizes.results += 1.0;
    memory.refresh(&state);
    assert!(memory.view(&state).cleaning.preview.is_none());
    let read = preview(&mut memory, &state);
    memory.answered(&read, &report(&["J2/results/b.csv"]));
    assert!(memory.act(Delete { confirmation: stale }, &state).is_err());
    state.folders[0].open = true;
    memory.refresh(&state);
    assert!(memory.view(&state).cleaning.preview.is_none());
    assert!(memory.view(&state).unfinished.iter().all(|f| !f.ticked));
}

#[test]
fn inside_follows_clean_and_undo_but_ignores_the_clock_and_other_folders() {
    let mut state = example();
    let mut memory = Memory::default();
    let read = request(memory.arrive("J1", &state));
    let file = Inside { category: files::Kind::Results, name: "a.csv".into(), mb: 2.0, times: 1 };
    let answer = Answer::Inside { folder: "J1".into(), files: vec![file] };
    assert!(memory.answered(&read, &answer));
    state.now += 2.0;
    state.folders[1].sizes.results = 0.0;
    assert_eq!(memory.refresh(&state), Next::Draw);
    assert_eq!(memory.view(&state).rows[0].inside.as_ref().unwrap().kinds[1].files.len(), 1);
    state.folders[0].sizes.results = 0.0;
    assert_eq!(request(memory.refresh(&state)), read);
    assert!(memory.view(&state).rows[0].inside.as_ref().unwrap().kinds[1].files.is_empty());
    memory.answered(&read, &Answer::Inside { folder: "J1".into(), files: vec![] });
    state.folders[0].sizes.results = 2.0;
    assert_eq!(request(memory.refresh(&state)), read);
    let other = request(memory.act(Open { folder: "J2".into() }, &state).unwrap());
    memory.answered(&read, &answer);
    memory.answered(&other, &Answer::refused("Folder unavailable."));
    let second = memory.view(&state).rows[1].inside.clone().unwrap();
    assert!(second.kinds[1].files.is_empty());
    assert_eq!(second.message, "Folder unavailable.");
}
