use super::{Answer, FilesIntent, Folder, Inside, Memory, Next, Order, Request, State, files};
use FilesIntent::*;
use comsolq_shared::files::Sizes;
use comsolq_shared::work::{Action, Context, Report};
use serde_json::json;

fn example() -> State {
    let folder = |id: &str, project: &str, open| Folder {
        id: id.into(),
        experiments: Default::default(),
        name: "sample".into(),
        project: project.into(),
        agent: "cli".into(),
        path: id.into(),
        runs: 1,
        files: 2,
        open,
        ended_at: 0.0,
        sizes: Sizes { original: 1.0, results: 2.0, ..Sizes::default() },
        unfetched: id == "J1",
        unfetched_count: u32::from(id == "J1"),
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
    if let Next::Ask(read) = memory.act(TickAll { picked: true }, state).unwrap() {
        let file = |name: &str, unfetched| json!({"category":"results","name":name,"mb":2.0,"unfetched":unfetched});
        let input = json!({"category":"original","name":"Clip.java","mb":1.0,"unfetched":false});
        let data = json!({"J1":[input,file("a.csv",true)], "J2":[input,file("b.csv",false)]});
        let reply = match &read {
            Request::Files(files::Request::Inside { folder }) => {
                Answer::Inside { folder: folder.clone(), files: serde_json::from_value(data[folder].clone()).unwrap() }
            }
            _ => Answer::Index(serde_json::from_value(data).unwrap()),
        };
        memory.answered(&read, &reply);
    }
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
    let active = request(memory.act(Tick { folder: "J3".into(), picked: true }, &state).unwrap());
    memory.answered(
        &active,
        &Answer::Inside {
            folder: "J3".into(),
            files: vec![Inside {
                created_at: None,
                modified_at: None,
                category: files::Kind::Original,
                name: "Clip.java".into(),
                mb: 1.0,
                unfetched: false,
            }],
        },
    );
    assert_eq!(memory.view(&state).cleaning.paths, "J3");
    assert!(memory.act(Preview, &state).is_err());
    let Request::Work(work) = preview(&mut memory, &state) else { panic!() };
    assert_eq!(work.context, Context { dry_run: true, ..Context::owner() });
    let Action::Clean { jobs, kinds, files: Some(paths), unfetched, preview: None, .. } = work.action else { panic!() };
    assert!(jobs.is_empty() && kinds.is_empty());
    assert_eq!(paths, ["J1/results/a.csv", "J2/results/b.csv"]);
    assert!(!unfetched);
    let view = memory.view(&state);
    assert!(view.cleaning.partly_ticked && !view.cleaning.warning.is_empty());
    assert!(view.unfinished[0].selectable && !view.unfinished[0].ticked);
    assert!(!view.rows[0].sizes[1].marked && view.rows[1].sizes[1].marked);
    assert!(!view.cleaning.kinds[2].enabled);
    memory.act(Unfetched { include: true }, &state).unwrap();
    assert!(memory.view(&state).rows[0].sizes[1].marked);
    let Request::Work(work) = request(memory.act(Preview, &state).unwrap()) else { panic!() };
    assert!(matches!(work.action, Action::Clean { unfetched: true, .. }));
    memory.act(Project { name: Some("fan-noise".into()) }, &state).unwrap();
    assert!(!memory.view(&state).cleaning.unfetched);
    assert!(memory.act(Preview, &state).is_err());
    memory.act(TickAll { picked: true }, &state).unwrap();
    let Request::Work(work) = request(memory.act(Preview, &state).unwrap()) else { panic!() };
    let Action::Clean { files: Some(paths), .. } = work.action else { panic!() };
    assert_eq!(paths, ["J1/original/Clip.java", "J1/results/a.csv"]);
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
    let file = Inside {
        created_at: None,
        modified_at: None,
        category: files::Kind::Results,
        name: "a.csv".into(),
        mb: 2.0,
        unfetched: true,
    };
    let answer = Answer::Inside { folder: "J1".into(), files: vec![file] };
    assert!(memory.answered(&read, &answer));
    state.now += 2.0;
    state.folders[1].sizes.results = 0.0;
    assert_eq!(memory.refresh(&state), Next::Draw);
    assert_eq!(memory.view(&state).rows[0].inside.as_ref().unwrap().kinds[1].files.len(), 2);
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

#[test]
fn nested_checks_are_exact_and_a_cancelled_preview_is_spent() {
    let mut state = example();
    state.folders[1].path = r"D:\jobs\J2".into();
    let mut memory = Memory::default();
    let a = request(memory.act(Open { folder: "J1".into() }, &state).unwrap());
    let b = request(memory.act(Open { folder: "J2".into() }, &state).unwrap());
    let file = |name: &str| Inside {
        created_at: None,
        modified_at: None,
        category: files::Kind::Results,
        name: name.into(),
        mb: 1.0,
        unfetched: false,
    };
    memory.answered(
        &b,
        &Answer::Inside { folder: "J2".into(), files: vec![file("J2.1/force.csv"), file("J2.10/force.csv")] },
    );
    memory.answered(&a, &Answer::Inside { folder: "J1".into(), files: vec![file("a.csv")] });
    let run = "J2/results/J2.1";
    memory.act(Open { folder: run.into() }, &state).unwrap();
    let path = format!("{run}/force.csv");
    memory.act(Tick { folder: run.into(), picked: true }, &state).unwrap();
    let view = memory.view(&state);
    assert!(view.rows.iter().all(|r| r.inside.is_some()));
    assert!(view.rows[1].mixed);
    assert_eq!(view.cleaning.paths, r"D:\jobs\J2\results\J2.1");
    let tree = &view.rows[1].inside.as_ref().unwrap().kinds[1].files;
    assert!(tree.iter().any(|f| f.ticked && f.key == path && f.label == "force.csv"));
    assert!(!tree.iter().any(|f| f.ticked && f.key.contains("J2.10")));
    memory.act(Tick { folder: run.into(), picked: false }, &state).unwrap();
    memory.act(Tick { folder: path.clone(), picked: true }, &state).unwrap();
    assert_eq!(memory.view(&state).cleaning.paths, r"D:\jobs\J2\results\J2.1\force.csv");
    let read = request(memory.act(Preview, &state).unwrap());
    assert!(
        matches!(&read, Request::Work(work) if matches!(&work.action, Action::Clean{files:Some(paths),..} if paths==std::slice::from_ref(&path)))
    );
    memory.answered(&read, &report(&["J2/results/J2.10/force.csv"]));
    assert!(memory.view(&state).cleaning.preview.is_none());
    let read = request(memory.act(Preview, &state).unwrap());
    memory.answered(&read, &report(&[&path]));
    let preview = memory.view(&state).cleaning.preview.unwrap();
    assert_eq!(preview.action, "Remove 1 file");
    assert!(preview.summary.contains("Run history stays."));
    memory.act(Cancel, &state).unwrap();
    assert!(memory.act(Delete { confirmation: preview.confirmation.unwrap() }, &state).is_err());
    assert!(memory.view(&state).cleaning.can_preview);
}

#[test]
fn partial_collection_invalidates_the_old_preview_and_refreshes_each_run() {
    let mut state = example();
    let batch = &mut state.folders[1];
    batch.unfetched = true;
    batch.unfetched_count = 2;
    let mut memory = Memory::default();
    let read = request(memory.arrive("J2", &state));
    let listing = |first_unfetched| Answer::Inside {
        folder: "J2".into(),
        files: vec![
            Inside {
                created_at: None,
                modified_at: None,
                category: files::Kind::Results,
                name: "J2.1/force.csv".into(),
                mb: 1.0,
                unfetched: first_unfetched,
            },
            Inside {
                created_at: None,
                modified_at: None,
                category: files::Kind::Results,
                name: "J2.2/force.csv".into(),
                mb: 1.0,
                unfetched: true,
            },
        ],
    };
    memory.answered(&read, &listing(true));
    let first = "J2/results/J2.1/force.csv";
    let select = Tick { folder: first.into(), picked: true };
    memory.act(select.clone(), &state).unwrap();
    assert!(!memory.view(&state).cleaning.warning.is_empty());
    let check = request(memory.act(Preview, &state).unwrap());
    memory.answered(&check, &report(&[]));
    assert!(memory.view(&state).cleaning.preview.is_some());

    state.folders[1].unfetched_count = 1;
    assert_eq!(request(memory.refresh(&state)), read);
    let reset = memory.view(&state).cleaning;
    assert!(reset.paths.is_empty() && reset.preview.is_none());
    memory.answered(&read, &listing(false));
    memory.act(select, &state).unwrap();
    assert!(memory.view(&state).cleaning.warning.is_empty());
    let check = request(memory.act(Preview, &state).unwrap());
    memory.answered(&check, &report(&[first]));
    let cleaned = memory.view(&state).cleaning;
    assert!(!cleaned.unfetched && cleaned.preview.unwrap().confirmation.is_some());
    memory.act(Cancel, &state).unwrap();
    memory.act(Tick { folder: "J2/results/J2.2/force.csv".into(), picked: true }, &state).unwrap();
    assert!(!memory.view(&state).cleaning.warning.is_empty());
}

#[test]
fn search_matches_can_be_folded_across_refreshes() {
    let mut state = example();
    state.folders.retain(|f| f.id == "J2");
    let mut memory = Memory::default();
    let read = request(memory.act(Find { text: "force.csv".into() }, &state).unwrap());
    let file = Inside {
        created_at: None,
        modified_at: None,
        category: files::Kind::Results,
        name: "J2.1/force.csv".into(),
        mb: 1.0,
        unfetched: false,
    };
    memory.answered(&read, &Answer::Inside { folder: "J2".into(), files: vec![file] });
    let visible =
        |memory: &Memory, state: &State| memory.view(state).rows[0].inside.as_ref().unwrap().kinds[1].files.len();
    assert_eq!(visible(&memory, &state), 3);
    let run = Open { folder: "J2/results/J2.1".into() };
    let root = Open { folder: "J2".into() };
    memory.act(run.clone(), &state).unwrap();
    assert_eq!(visible(&memory, &state), 2);
    memory.act(root.clone(), &state).unwrap();
    state.now += 2.0;
    assert_eq!(memory.refresh(&state), Next::Draw);
    assert!(memory.view(&state).rows[0].inside.is_none());
    memory.act(root, &state).unwrap();
    assert_eq!(visible(&memory, &state), 2);
    memory.act(run, &state).unwrap();
    assert_eq!(visible(&memory, &state), 3);
}

#[test]
fn a_new_search_drops_pending_pages_and_keeps_path_and_project_terms() {
    let mut state = example();
    for folder in &mut state.folders {
        folder.files = 6000;
    }
    let mut memory = Memory::default();
    let stale = request(memory.act(Find { text: "old".into() }, &state).unwrap());
    assert_eq!(memory.act(Find { text: "FAN-noise  results/J1.1/É".into() }, &state).unwrap(), Next::Draw);
    memory.answered(&stale, &Answer::Index(Default::default()));
    let first = request(memory.next_page());
    let Request::Files(files::Request::Index { folders }) = &first else { panic!() };
    assert_eq!(folders.len(), 1);
    let file = Inside {
        created_at: None,
        modified_at: None,
        category: files::Kind::Results,
        name: "J1.1/é.csv".into(),
        mb: 2.,
        unfetched: false,
    };
    assert!(folders[0].accepts(&file));
    memory.answered(&first, &Answer::Index([("J1".to_owned(), vec![file])].into()));
    let second = request(memory.next_page());
    let Request::Files(files::Request::Index { folders }) = &second else { panic!() };
    assert_eq!(folders[0].id, "J2");
    memory.act(Find { text: "".into() }, &state).unwrap();
    memory.answered(&second, &Answer::Index(Default::default()));
    assert_eq!(memory.next_page(), Next::Draw);
    assert!(memory.index.is_empty());
    assert_eq!(memory.view(&state).rows.len(), 2);
}

#[test]
fn overlapping_experiment_batches_keep_natural_order_and_original_paths() {
    use comsolq_shared::experiment::Experiment;
    let mut state = example();
    let number = |set| Experiment::new("FN".into(), 8, 1, set, None, None, Some("W".into()));
    let batch = &mut state.folders[0];
    batch.experiments = [("J1.1".into(), number(10)), ("J1.2".into(), number(1))].into();
    batch.runs = 2;
    batch.files = 100;
    state.folders[1].experiments.insert("J2".into(), number(2));
    let mut memory = Memory::default();
    let read = request(memory.enter(&state));
    let Request::Files(files::Request::Index { folders }) = &read else { panic!() };
    assert_eq!(folders.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["J1", "J2"]);
    let file = |name: &str| Inside {
        category: files::Kind::Results,
        name: name.into(),
        mb: 1.,
        unfetched: false,
        created_at: None,
        modified_at: None,
    };
    let mut batch = vec![file("J1.1/a.csv")];
    batch.extend((0..99).map(|n| file(&format!("J1.2/part{n}.csv"))));
    let data = [("J1".into(), batch), ("J2".into(), vec![file("b.csv"), file("c.csv")])].into();
    memory.answered(&read, &Answer::Index(data));
    let list = memory.view(&state).list.unwrap();
    assert_eq!(list.lines[0].job, "FN8.1.10-W");
    assert_eq!(list.lines[0].key, "J1/results/J1.1/a.csv");
    assert_eq!(list.lines[1].job, "FN8.1.2-W");
    assert_eq!(list.lines[3].job, "FN8.1.1-W");

    state.folders.truncate(1);
    let mut tree = Memory::default();
    let read = request(tree.act(Find { text: "FN8.1.10-W".into() }, &state).unwrap());
    let files = vec![file("J1.1/a.csv"), file("J1.2/b.csv")];
    tree.answered(&read, &Answer::Inside { folder: "J1".into(), files });
    let view = tree.view(&state);
    assert_eq!(view.rows[0].name, "FN8.1.10-W · sample");
    assert_eq!(view.rows[0].count, "1 file");
    assert_eq!(view.rows[0].id, "J1");
}

#[test]
fn list_only_reads_the_first_page_until_a_global_sort_or_selection() {
    let mut state = example();
    for f in &mut state.folders {
        f.files = 100;
    }
    let mut memory = Memory::default();
    let first = request(memory.enter(&state));
    let Request::Files(files::Request::Index { folders }) = &first else { panic!() };
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].id, "J3");
    let sample = |at: f64| {
        (0..100)
            .map(|n| Inside {
                category: files::Kind::Results,
                name: format!("part{n}.csv"),
                mb: 0.25,
                unfetched: false,
                created_at: None,
                modified_at: (n != 0).then_some(at + n as f64),
            })
            .collect::<Vec<_>>()
    };
    memory.answered(&first, &Answer::Index([("J3".into(), sample(100.))].into()));
    let list = memory.view(&state).list.unwrap();
    assert_eq!(list.position, "1–100 of 300");
    assert_eq!(list.lines[0].created, "—");
    assert_eq!(list.lines[0].file_type, "CSV");
    assert!(list.next && !list.previous);
    let by_time = By { order: super::FileOrder::Modified };
    let all = request(memory.act(by_time.clone(), &state).unwrap());
    memory.answered(&all, &Answer::Index([("J2".into(), sample(300.)), ("J1".into(), sample(500.))].into()));
    let view = memory.view(&state).list.unwrap();
    assert_eq!(view.lines[0].key, "J1/results/part99.csv");
    memory.act(Tick { folder: view.lines[0].key.clone(), picked: true }, &state).unwrap();
    assert!(memory.view(&state).list.unwrap().lines[0].ticked);
    memory.act(by_time, &state).unwrap();
    assert_eq!(memory.view(&state).list.unwrap().lines[0].key, "J3/results/part1.csv");
    for _ in 0..2 {
        memory.act(Step { forward: true }, &state).unwrap();
    }
    let last = memory.view(&state).list.unwrap();
    assert_eq!(last.lines[99].modified, "—");
    assert!(last.previous && !last.next);
    memory.leave();
    assert!(memory.index.is_empty());
    assert_eq!(memory.refresh(&state), Next::Draw);
    let reload = request(memory.enter(&state));
    memory.answered(
        &reload,
        &Answer::Index([("J1".into(), sample(500.)), ("J2".into(), sample(300.)), ("J3".into(), sample(100.))].into()),
    );
    assert_eq!(memory.view(&state).list.unwrap().position, last.position);
    memory.act(Layout { list: false }, &state).unwrap();
    let tree = memory.view(&state);
    assert!(tree.list.is_none());
    assert!(!tree.cleaning.paths.is_empty());
}
