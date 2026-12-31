//! ```text
//!  engine ---- State ---> Window ---- View ---> a front end draws it
//!         <-- Request ---        <-- Intent ---  and says what the owner did
//! ```
//!
//! [`Window`] routes intents between independent pages. Both desktops and the CLI share the wording.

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
