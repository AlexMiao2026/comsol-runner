//! The five pages: what they show and what can be done on them.
//!
//! ```text
//!  engine ---- State ---> Window ---- View ---> a front end draws it
//!         <-- Request ---        <-- Intent ---  and says what the owner did
//! ```
//!
//! A front end decides nothing and writes no sentence of its own, so the windows on Windows and on the Mac and the
//! command say the same. Each page has a folder here and knows nothing of the others: its `Memory` is what the
//! window remembers of it, `act` answers to an intent, `view` makes what is drawn. [`Window`] holds them together.

pub mod files;
pub mod jobs;
pub mod projects;
pub mod queue;
pub mod settings;
pub mod shared;
pub mod window;

mod example;
mod link;

pub use link::Source;
pub use window::{Intent, Page, PageName, Screen, View, Window};

#[cfg(feature = "swift")]
uniffi::setup_scaffolding!("pages");
