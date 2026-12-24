//! The window on Windows. It hands every view to the page and every intent to `comsolq-pages`, and knows nothing
//! of jobs, files or computers.
//!
//! `comsol-runner --example` shows an afternoon that never happened, without an engine.

// Without a console window next to it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use comsolq_pages::{Intent, Screen, Source, View, Window};
use comsolq_shared::connection::home;
use std::sync::{Arc, Mutex, PoisonError};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

const WINDOW: &str = "main";

/// Where the page listens. It asks again when it is loaded again.
#[derive(Clone, Default)]
struct Page(Arc<Mutex<Option<Channel<View>>>>);

struct WebView {
    app: AppHandle,
    page: Page,
}

impl Screen for WebView {
    fn show(&self, view: View) {
        // Neither can be told anything any more while the window closes.
        if let Some(window) = self.app.get_webview_window(WINDOW) {
            let _ = window.set_title(&view.title);
        }
        if let Some(page) = &*self.page.0.lock().unwrap_or_else(PoisonError::into_inner) {
            let _ = page.send(view);
        }
    }
}

#[tauri::command]
fn attach(screen: Channel<View>, page: State<Page>, window: State<Window>) {
    *page.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(screen);
    window.redraw();
}

#[tauri::command]
fn send(intent: Intent, window: State<Window>) {
    window.send(intent);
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
        .setup(move |app| {
            let page = Page::default();
            app.manage(page.clone());
            app.manage(Window::open(source, WebView { app: app.handle().clone(), page }));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![attach, send])
        .run(tauri::generate_context!())
        .expect("the window can be opened");
}
