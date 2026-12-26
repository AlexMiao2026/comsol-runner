//! The way from the pages to Swift: views go out, intents come in. All types are those of `comsolq-pages`.

use comsolq_pages::shared::Sidebar;
use comsolq_pages::{Intent, Screen, Source, View, Window};
use comsolq_shared::connection::home;
use std::sync::Arc;

uniffi::setup_scaffolding!("bridge");

/// Implemented in Swift. It is called on a thread of its own, one view after the other.
#[uniffi::export(with_foreign)]
pub trait Drawing: Send + Sync {
    fn show(&self, view: View);
    fn files_status(&self, title: String, clock: String, free: String, sidebar: Sidebar);
}

struct Swift(Arc<dyn Drawing>);

impl Screen for Swift {
    fn compact(&self) -> bool {
        true
    }

    fn show(&self, view: View) {
        self.0.show(view);
    }

    fn files_status(&self, title: String, clock: String, free: String, sidebar: Sidebar) -> bool {
        self.0.files_status(title, clock, free, sidebar);
        true
    }
}

/// Lives as long as the window.
#[derive(uniffi::Object)]
pub struct Runner {
    window: Window,
}

#[uniffi::export]
impl Runner {
    /// With `example` it shows an afternoon that never happened, without an engine.
    #[uniffi::constructor]
    pub fn new(example: bool, drawing: Arc<dyn Drawing>) -> Arc<Self> {
        let source = if example { Source::Example } else { Source::Engine { home: home() } };
        Arc::new(Self { window: Window::open(source, Swift(drawing)) })
    }

    pub fn set_visible(&self, visible: bool) {
        self.window.set_visible(visible);
    }

    /// Returns at once. What comes of it is in the next view.
    pub fn send(&self, intent: Intent) {
        self.window.send(intent);
    }
}
