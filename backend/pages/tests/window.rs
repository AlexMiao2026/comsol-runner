use comsolq_pages::files::{FilesIntent, FilesView, Order};
use comsolq_pages::queue::{LaneHeight, Look, QueueIntent, QueueView};
use comsolq_pages::settings::{Limit, SettingsIntent, SettingsView};
use comsolq_pages::{Intent, Page, PageName, Source, View, Window};
use comsolq_shared::connection::Listener;
use comsolq_shared::{Answer, Call, OWNER, Request, State, queue, work::Context};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

struct Screen(Sender<View>);

impl comsolq_pages::Screen for Screen {
    fn show(&self, view: View) {
        let _ = self.0.send(view);
    }
}

struct Seen {
    window: Window,
    views: Receiver<View>,
}

impl Seen {
    fn open(source: Source) -> Self {
        let (sender, views) = mpsc::channel();
        Self { window: Window::open(source, Screen(sender)), views }
    }

    fn until(&self, wanted: impl Fn(&View) -> bool) -> View {
        loop {
            let view = self.views.recv_timeout(Duration::from_secs(5)).expect("the window shows it");
            if wanted(&view) {
                return view;
            }
        }
    }

    fn queue(&self, intent: QueueIntent) -> QueueView {
        self.window.send(Intent::Queue(intent));
        let Some(Page::Queue(view)) = self.until(|_| true).page else { panic!("another page") };
        view
    }

    fn files(&self, intent: FilesIntent) -> FilesView {
        self.window.send(Intent::Files(intent));
        let Some(Page::Files(view)) = self.until(|_| true).page else { panic!("another page") };
        view
    }

    fn settings(&self, intent: SettingsIntent) -> SettingsView {
        self.window.send(Intent::Settings(intent));
        let Some(Page::Settings(view)) = self.until(|_| true).page else { panic!("another page") };
        view
    }
}

fn example(page: PageName) -> Seen {
    let seen = Seen::open(Source::Example);
    seen.until(|view| view.page.is_some());
    seen.window.send(Intent::Show { page });
    seen.until(|view| view.tabs.iter().any(|tab| tab.page == page && tab.choice.picked));
    seen
}

#[test]
fn the_queue_counts_filters_and_opens() {
    let seen = example(PageName::Queue);
    let all = seen.queue(QueueIntent::Span { minutes: 0 });
    let counts: Vec<_> = all.counts.iter().map(|c| (c.look, c.jobs)).collect();
    assert_eq!(
        counts,
        [(Look::Running, 4), (Look::Waiting, 34), (Look::Done, 14), (Look::Failed, 1), (Look::Stopped, 0)]
    );
    assert_eq!(all.running_title, "Running · 4");
    assert_eq!(all.waiting_title, "Queued · 34");
    assert_eq!(all.finished_title, "Finished · 15");
    assert_eq!(all.finished.len(), 15);
    assert_eq!(all.active.len(), 4);
    assert!(all.active.iter().all(|r| r.started.len() == 8 && r.ended == "—" && r.elapsed != "—"));
    assert!(all.rows.iter().all(|r| r.started == "—" && r.ended == "—"));
    assert!(all.finished.iter().all(|r| r.ended.len() == 8));
    assert!(seen.queue(QueueIntent::ToggleFinished).collapsed);
    assert!(!seen.queue(QueueIntent::ToggleFinished).collapsed);
    assert_eq!(all.rows[0].id, "J146");
    assert_eq!(all.rows[0].priority, "Cutoff");
    assert!(all.rows[0].resume.contains("Windows"));
    assert_eq!(all.rows[4].machine, "Mac");
    assert_eq!(all.rows[4].system, Some(comsolq_pages::shared::System::Mac));
    assert_eq!(all.rows[5].machine, "Any computer");
    assert_eq!(all.rows[5].system, None);
    assert_eq!(all.schedule.lanes[0].core_usage, "22 / 24 cores");
    assert_eq!(all.schedule.lanes[1].progress.len(), 2);
    assert_eq!(
        all.rows.iter().filter_map(|row| row.place).collect::<Vec<_>>(),
        (1..=15).collect::<Vec<_>>(),
        "what waits is numbered"
    );

    let failed = seen.queue(QueueIntent::Look { look: Look::Failed });
    assert!(failed.rows.is_empty());
    assert_eq!(failed.finished.len(), 1);
    assert_eq!(failed.finished[0].machine, "Mac");
    assert_eq!(failed.finished[0].priority, "Mid");
    assert_eq!(failed.schedule, all.schedule);
    let filtered = seen.queue(QueueIntent::TimelineLook { look: Look::Failed });
    let clips = filtered.schedule.lanes.iter().flat_map(|lane| &lane.clips).collect::<Vec<_>>();
    assert!(!clips.is_empty() && clips.iter().all(|clip| clip.look == Look::Failed));
    seen.queue(QueueIntent::Look { look: Look::Failed });
    let found = seen.queue(QueueIntent::Find { text: "clip 14".into() });
    assert_eq!(
        found.rows.iter().map(|row| &*row.id).collect::<Vec<_>>(),
        ["J143"],
        "a width of 14 mm occurs in one batch"
    );
    assert_eq!(found.schedule, filtered.schedule);
    seen.queue(QueueIntent::TimelineLook { look: Look::Failed });
    seen.queue(QueueIntent::Find { text: String::new() });

    let open = seen.queue(QueueIntent::Open { id: "J143.4".into() });
    let detail = open.rows.iter().find_map(|row| row.detail.as_ref()).expect("one row is open");
    let runs = detail.runs.as_ref().unwrap();
    assert_eq!(runs.tiles.len(), 10);
    assert!(runs.tiles.iter().all(|tile| matches!(tile.look, Look::Waiting | Look::Paused)));
    assert!(runs.tiles[1].picked && detail.facts.as_ref().unwrap().title.ends_with("J143.4"));
    assert!(open.selected.is_none());
    assert!(open.schedule.lanes.iter().flat_map(|lane| &lane.clips).all(|clip| !clip.picked && clip.job != "J143.4"));
    assert!(
        seen.queue(QueueIntent::Open { id: "J143.4".into() }).rows.iter().all(|row| row.detail.is_none()),
        "the same again closes it"
    );
}

#[test]
fn runs_never_lie_on_each_other() {
    let seen = example(PageName::Queue);
    for minutes in [0, 30, 480] {
        for lane in seen.queue(QueueIntent::Span { minutes }).schedule.lanes {
            for (i, a) in lane.clips.iter().enumerate() {
                assert!(
                    a.top + a.rows <= lane.rows && a.left >= 0.0 && a.left + a.width <= 1.0 + 1e-9,
                    "{} leaves the track",
                    a.job
                );
                for b in &lane.clips[i + 1..] {
                    let rows = a.top < b.top + b.rows && b.top < a.top + a.rows;
                    let time = a.left + 1e-3 < b.left + b.width && b.left + 1e-3 < a.left + a.width;
                    assert!(!(rows && time), "{} lies on {} at {minutes} minutes", a.job, b.job);
                }
            }
        }
    }
}

#[test]
fn a_job_leads_to_its_folder() {
    let seen = example(PageName::Queue);
    seen.window.send(Intent::Queue(QueueIntent::Files { job: "J142".into() }));
    let inside = |view: &View| match &view.page {
        Some(Page::Files(files)) => files.unfinished.iter().chain(&files.rows).find_map(|row| row.inside.clone()),
        _ => None,
    };
    let open = inside(
        &seen.until(|view| inside(view).is_some_and(|open| open.kinds.iter().any(|kind| !kind.files.is_empty()))),
    )
    .unwrap();
    assert!(open.path.ends_with("J142"));
    assert!(open.kinds[0].files.iter().any(|file| file.name.ends_with(".java")));
}

#[test]
fn folders_are_sorted_and_summed_up() {
    let seen = example(PageName::Files);
    let newest = seen.files(FilesIntent::Sort { order: Order::Newest });
    assert!(newest.newest_first && !newest.unfinished.is_empty());
    let shares: f64 = newest.columns.iter().filter(|c| c.order != Order::All).map(|c| c.share).sum();
    assert!((shares - 1.0).abs() < 1e-9);
    let model = seen.files(FilesIntent::Sort { order: Order::Model });
    let parts: Vec<f64> = model.rows.iter().map(|row| row.sizes[2].part).collect();
    assert!(parts.is_sorted_by(|a, b| a >= b));
    let one = seen.files(FilesIntent::Project { name: Some("snap-clip".into()) });
    assert!(!one.rows.is_empty() && one.rows.iter().all(|row| row.about.contains("snap-clip")));
    let nothing = seen.files(FilesIntent::Find { text: "no such folder".into() });
    assert_eq!(nothing.nothing, "No folder matches.");
}

#[test]
fn a_limit_follows_the_mouse_and_goes_back_when_it_is_refused() {
    let seen = example(PageName::Settings);
    let drag = SettingsIntent::Drag { machine: "win".into(), limit: Limit::Cores, value: 20 };
    let cores = |view: &SettingsView| view.cards[0].core_gauge.text.clone();
    assert_eq!(cores(&seen.settings(drag)), "20 of 24");
    seen.window.send(Intent::Settings(SettingsIntent::Limit { machine: "win".into(), limit: Limit::Cores, value: 20 }));
    let refused = seen.until(|view| view.note.is_some());
    assert!(refused.note.unwrap().bad, "nothing changes in the example");
    let Some(Page::Settings(view)) = refused.page else { panic!("another page") };
    assert_eq!(cores(&view), "24 of 24");
}

#[test]
fn the_example_window_never_opens_real_folders_or_changes_the_queue() {
    let seen = example(PageName::Files);
    seen.window.send(Intent::Files(FilesIntent::Reveal { folder: "J142".into() }));
    let note = seen.until(|view| view.note.is_some()).note.unwrap();
    assert!(note.bad && note.text.contains("example") && note.undo.is_none());
    let seen = example(PageName::Queue);
    seen.window.send(Intent::Queue(QueueIntent::Pause { paused: true }));
    let view = seen.until(|view| view.note.is_some());
    assert!(view.note.is_some_and(|note| note.bad && note.undo.is_none()));
    assert!(matches!(view.page, Some(Page::Queue(queue)) if !queue.paused));
}

#[test]
fn window_undo_numbers_do_not_lose_precision_in_the_browser() {
    let number = i64::MAX.to_string();
    let note = comsolq_pages::window::Note { text: "Paused.".into(), bad: false, undo: Some(number.clone()) };
    let encoded = serde_json::to_value(&note).unwrap();
    assert_eq!(encoded["undo"], number);
    let intent: Intent = serde_json::from_value(serde_json::json!({"undo":{"number":encoded["undo"]}})).unwrap();
    assert_eq!(intent, Intent::Undo { number });
}

#[test]
fn window_routes_a_real_socket_reply_after_switching_tabs_and_undoes_the_same_change() {
    let temp = std::env::temp_dir().canonicalize().unwrap();
    let home = temp.join(format!("cq-window-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let listener = Listener::bind(&home).unwrap();
    let (connections, requests) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let mut connection = listener.accept().unwrap();
            connection.wait_at_most(Some(Duration::from_secs(5))).unwrap();
            let call = connection.receive::<Call>().unwrap().unwrap();
            connections.send((connection, call)).unwrap();
        }
    });
    let expect = |request| {
        let (connection, call) = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(call, Call { who: OWNER.into(), request, command: None });
        connection
    };
    let seen = Seen::open(Source::Engine { home: home.clone() });
    let mut watch = expect(Request::Watch);
    watch.send(&Answer::State(Box::<State>::default())).unwrap();
    seen.until(|view| view.page.is_some());
    seen.window.send(Intent::Queue(QueueIntent::Pause { paused: true }));
    let mut change = expect(queue::Request::Pause { paused: true }.into());
    seen.window.send(Intent::Show { page: PageName::Settings });
    seen.until(|view| matches!(view.page, Some(Page::Settings(_))));
    change.send(&Answer::done("Paused.", Some(31))).unwrap();
    let changed = seen.until(|view| view.note.is_some());
    assert!(matches!(changed.page, Some(Page::Settings(_))));
    let number = changed.note.unwrap().undo.unwrap();
    assert_eq!(number, "31");
    seen.window.send(Intent::Undo { number });
    let mut undo = expect(Request::Undo { number: 31, context: Context::owner() });
    undo.send(&Answer::done("Resumed.", None)).unwrap();
    seen.until(|view| view.note.as_ref().is_some_and(|note| note.text == "Resumed." && note.undo.is_none()));
    drop((seen, watch, change, undo));
    server.join().unwrap();
    assert_eq!(home.canonicalize().unwrap().parent(), Some(temp.as_path()));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn timeline_view_reopens_live_with_the_last_scale_and_idle_setting() {
    use std::fs;

    let temp = std::env::temp_dir().canonicalize().unwrap();
    let home = temp.join(format!("cq-axis-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let file = home.join("timeline-view.json");
    let listener = Listener::bind(&home).unwrap();
    let mut watches = Vec::new();
    let example: serde_json::Value = serde_json::from_str(include_str!("../example/afternoon.json")).unwrap();
    let machines = &example["state"]["machines"];
    let mut open = |now| {
        let seen = Seen::open(Source::Engine { home: home.clone() });
        let mut watch = listener.accept().unwrap();
        watch.wait_at_most(Some(Duration::from_secs(5))).unwrap();
        assert_eq!(watch.receive::<Call>().unwrap().unwrap().request, Request::Watch);
        let machines = serde_json::from_value(machines.clone()).unwrap();
        watch.send(&Answer::State(Box::new(State { now, machines, ..State::default() }))).unwrap();
        watches.push(watch);
        let Some(Page::Queue(queue)) = seen.until(|v| v.page.is_some()).page else { panic!() };
        (seen, queue)
    };
    let picked = |queue: &QueueView, minutes| queue.spans.iter().any(|s| s.minutes == minutes && s.choice.picked);
    let now = 1_700_000_000.0;
    let (seen, initial) = open(now);
    assert!(picked(&initial, 15) && !initial.schedule.compress_idle);
    seen.queue(QueueIntent::Width { pixels: 640.0 });
    assert!(!file.exists());
    assert_eq!(initial.spans.iter().map(|s| s.minutes).collect::<Vec<_>>(), [15, 60, 240, 1440]);
    seen.queue(QueueIntent::ShowRam { enabled: false });
    seen.queue(QueueIntent::ShowNext { enabled: false });
    seen.queue(QueueIntent::Span { minutes: 60 });
    seen.queue(QueueIntent::CompressIdle { enabled: true });
    seen.queue(QueueIntent::ResizeLanes { heights: vec![LaneHeight { machine: "win".into(), pixels: 183 }] });
    drop(seen);

    let (seen, preset) = open(now);
    assert_eq!(preset.schedule.lanes[0].plot_height, 183);
    let reset = seen.queue(QueueIntent::ResizeLanes { heights: vec![] });
    assert!(reset.schedule.lanes.iter().all(|lane| lane.plot_height == lane.default_height && lane.bars.is_empty()));
    seen.window.redraw();
    let restored_options = seen.until(|_| true).timeline_options;
    assert!(!restored_options.show_ram && !restored_options.show_next);
    assert!(picked(&preset, 60) && preset.schedule.compress_idle);
    seen.queue(QueueIntent::Span { minutes: 1440 });
    let zoom = seen.queue(QueueIntent::Wheel { at: 0.25, inward: true });
    assert!(zoom.schedule.live && zoom.spans.iter().all(|s| !s.choice.picked));
    drop(seen);

    let (seen, restored) = open(now + 600.0);
    assert_eq!(restored.schedule.lanes[0].plot_height, initial.schedule.lanes[0].plot_height);
    assert!(restored.schedule.live && restored.schedule.compress_idle && restored.schedule.can_zoom_out);
    let clock = comsolq_shared::words::clock;
    assert_eq!(restored.schedule.short_range, format!("{} – {}", clock(now + 600.0 - 43_200.0), clock(now + 600.0)));
    assert!(picked(&seen.queue(QueueIntent::Wheel { at: 0.5, inward: false }), 1440));
    seen.queue(QueueIntent::Span { minutes: 0 });
    drop(seen);

    let (seen, all) = open(now);
    assert!(all.spans.iter().all(|s| !s.choice.picked) && all.schedule.compress_idle);
    fs::write(&file, "{").unwrap();
    seen.window.redraw();
    seen.until(|v| v.page.is_some());
    seen.queue(QueueIntent::Span { minutes: 0 });
    drop(seen);
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    let (seen, recovered) = open(now);
    assert_eq!(recovered, initial);
    drop(seen);
    fs::write(&file, r#"{"width_ms":9223372036854775807,"span_ms":0,"compress_idle":true}"#).unwrap();
    let (seen, invalid) = open(now);
    assert_eq!(invalid, initial);
    seen.queue(QueueIntent::Span { minutes: 1 });
    for _ in 0..6 {
        seen.queue(QueueIntent::Focus { at: 0.5 });
    }
    let focused = seen.queue(QueueIntent::Live);
    assert!(focused.schedule.range.contains('.'));
    drop(seen);
    let (seen, reopened) = open(now);
    assert_eq!(reopened, focused);
    drop((seen, watches, listener));
    assert_eq!(home.canonicalize().unwrap().parent(), Some(temp.as_path()));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn without_an_engine_the_window_says_so_and_offers_to_start_it() {
    let nowhere = std::env::temp_dir().join(format!("comsolq-{}-nowhere", std::process::id()));
    let seen = Seen::open(Source::Engine { home: nowhere });
    let view = seen.until(|view| view.lost.is_some());
    assert_eq!(view.page, None);
    let lost = view.lost.unwrap();
    assert_eq!((&*lost.text, &*lost.start), ("The engine is not running.", "Start it"));
}

#[test]
fn hidden_windows_accept_intents_and_only_deliver_the_latest_page_on_return() {
    let seen = Seen::open(Source::Example);
    seen.until(|view| view.page.is_some());
    seen.window.set_visible(false);
    seen.window.send(Intent::Show { page: PageName::Files });
    seen.window.send(Intent::Files(FilesIntent::Sort { order: Order::Name }));
    seen.window.redraw();
    assert!(matches!(seen.views.recv_timeout(Duration::from_millis(100)), Err(mpsc::RecvTimeoutError::Timeout)));
    seen.window.set_visible(true);
    let view = seen.views.recv_timeout(Duration::from_secs(3)).unwrap();
    let Some(Page::Files(files)) = view.page else { panic!("expected Files") };
    assert_eq!(files.sort, Order::Name);
    assert!(matches!(seen.views.recv_timeout(Duration::from_millis(100)), Err(mpsc::RecvTimeoutError::Timeout)));
}
