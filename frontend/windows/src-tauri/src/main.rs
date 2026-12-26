//! The window on Windows. It hands every view to the page and every intent to `comsolq-pages`, and knows nothing
//! of jobs, files or computers.
//!
//! `comsol-runner --example` shows an afternoon that never happened, without an engine.

// Without a console window next to it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod changes;

use comsolq_pages::queue::labels::{self, LabelBox};
use comsolq_pages::shared::Sidebar;
use comsolq_pages::{Intent, Screen, Source, View, Window};
use comsolq_shared::connection::home;
use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

const WINDOW: &str = "main";

#[derive(serde::Serialize)]
#[serde(untagged)]
enum Frame {
    View(Box<View>),
    Changes { changes: serde_json::Value },
    Files { title: String, clock: String, free: String, sidebar: Sidebar },
}

/// Where the page listens. It asks again when it is loaded again.
#[derive(Clone, Default)]
struct Page(Arc<Mutex<Option<Listener>>>);

struct Listener {
    channel: Channel<Frame>,
    previous: Option<serde_json::Value>,
}

impl Listener {
    fn show(&mut self, view: View) {
        // Cache only a bounded live frame. Complete lists and file trees never enter this cache.
        let live = matches!(&view.page, Some(comsolq_pages::Page::Queue(queue))
            if (queue.reuse_lists || (queue.rows.is_empty() && queue.finished.is_empty()))
                && queue.active.len() <= 32 && queue.selected.is_none()
                && queue.schedule.lanes.iter().map(|lane| lane.clips.len()).sum::<usize>() <= 256);
        let current = live.then(|| serde_json::to_value(&view).ok()).flatten();
        let frame = if let (Some(old), Some(new)) = (&self.previous, &current)
            && old["page"]["queue"]["reuseLists"] == new["page"]["queue"]["reuseLists"]
        {
            let Some(changes) = changes::between(old, new) else { return };
            Frame::Changes { changes }
        } else {
            Frame::View(Box::new(view))
        };
        self.previous = if self.channel.send(frame).is_ok() { current } else { None };
    }
}

struct WebView {
    app: AppHandle,
    page: Page,
    title: RefCell<String>,
}

impl WebView {
    fn title(&self, value: &str) {
        let mut current = self.title.borrow_mut();
        if *current != value
            && let Some(window) = self.app.get_webview_window(WINDOW)
            && window.set_title(value).is_ok()
        {
            value.clone_into(&mut current);
        }
    }
}

impl Screen for WebView {
    fn compact(&self) -> bool {
        true
    }

    fn show(&self, view: View) {
        self.title(&view.title);
        if let Some(page) = &mut *self.page.0.lock().unwrap_or_else(PoisonError::into_inner) {
            page.show(view);
        }
    }

    fn files_status(&self, title: String, clock: String, free: String, sidebar: Sidebar) -> bool {
        self.title(&title);
        if let Some(page) = &*self.page.0.lock().unwrap_or_else(PoisonError::into_inner) {
            return page.channel.send(Frame::Files { title, clock, free, sidebar }).is_ok();
        }
        false
    }
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "WebView2 exposes memory management through COM on the UI thread")]
fn set_memory_target(webview: &tauri::webview::PlatformWebview, idle: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
    };
    use windows_core::Interface;
    let level =
        if idle { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
    // SAFETY: with_webview runs on the owning thread and keeps the controller alive for this call.
    // Older runtimes without this interface retain their normal memory policy.
    if let Ok(view) = unsafe { webview.controller().CoreWebView2() }
        && let Ok(control) = view.cast::<ICoreWebView2_19>()
        && let Err(error) = unsafe { control.SetMemoryUsageTargetLevel(level) }
    {
        eprintln!("Could not change the window memory target: {error}");
    }
}

#[derive(Default)]
struct Visibility {
    document_hidden: bool,
    paused: bool,
}

impl Visibility {
    fn update(&mut self, document: Option<bool>, minimized: bool) -> Option<bool> {
        if let Some(show) = document {
            self.document_hidden = !show;
        }
        let pause = self.document_hidden || minimized;
        if pause == self.paused {
            return None;
        }
        self.paused = pause;
        Some(!pause)
    }
}

// WebView2 can keep the document visible while the native window is minimized.
fn visibility(webview: &tauri::WebviewWindow, document: Option<bool>) -> tauri::Result<()> {
    let minimized = webview.is_minimized()?;
    let Some(window) = webview.try_state::<Window>() else { return Ok(()) };
    let state = webview.state::<Mutex<Visibility>>();
    let show = state.lock().unwrap_or_else(PoisonError::into_inner).update(document, minimized);
    if let Some(show) = show {
        window.set_visible(show);
        #[cfg(windows)]
        webview.with_webview(move |platform| set_memory_target(&platform, !show))?;
    }
    Ok(())
}

#[tauri::command]
fn visible(show: bool, webview: tauri::WebviewWindow) -> tauri::Result<()> {
    visibility(&webview, Some(show))
}

#[tauri::command]
fn attach(screen: Channel<Frame>, page: State<Page>, window: State<Window>) {
    *page.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Listener { channel: screen, previous: None });
    window.redraw();
}

#[tauri::command]
fn send(intent: Intent, window: State<Window>) {
    window.send(intent);
}

#[tauri::command]
fn place_labels(boxes: Vec<LabelBox>, widths: Vec<f64>, width: f64, height: f64) -> Vec<Option<LabelBox>> {
    labels::place_labels(boxes, widths, 0., width, Some(height))
}

fn to_front(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn main() {
    let example = std::env::args().any(|arg| arg == "--example");
    let source = if example { Source::Example } else { Source::Engine { home: home() } };
    tauri::Builder::default()
        // First, so that a second start ends before it does anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| to_front(app)))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .manage(Mutex::new(Visibility::default()))
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(_))
                && let Some(webview) = window.get_webview_window(WINDOW)
                && let Err(error) = visibility(&webview, None)
            {
                eprintln!("Could not update visibility: {error}");
            }
        })
        .setup(move |app| {
            let page = Page::default();
            app.manage(page.clone());
            app.manage(Window::open(source, WebView { app: app.handle().clone(), page, title: RefCell::default() }));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![attach, send, visible, place_labels])
        .run(tauri::generate_context!())
        .expect("the window can be opened");
}

#[test]
fn visibility_requires_both_the_window_and_its_document() {
    let mut visible = Visibility::default();
    assert_eq!(visible.update(Some(true), false), None);
    assert_eq!(visible.update(None, true), Some(false));
    assert_eq!(visible.update(Some(true), true), None);
    assert_eq!(visible.update(None, false), Some(true));
    assert_eq!(visible.update(Some(false), false), Some(false));
    assert_eq!(visible.update(None, true), None);
    assert_eq!(visible.update(None, false), None);
    assert_eq!(visible.update(Some(true), false), Some(true));
}
