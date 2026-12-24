//! The COMSOL runner itself. It has no window, and it goes on when all windows are closed.
//!
//! ```text
//!  comsolq, window --- socket ---> shared/doors.rs --- one queue of orders ---> engine.rs
//!                                                                                |
//!                            one folder for each page: queue/  files/  settings/ |
//!                                                                                v
//!                                                                    database, job folders
//! ```
//!
//! One thread owns the database and the state, so no two changes can meet.

// Without a console window of its own.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod bridge;
mod engine;
mod execution;
mod files;
mod gateway;
mod operations;
mod queue;
#[cfg(all(windows, feature = "restart-probe"))]
mod restart_probe;
mod settings;
mod shared;
mod submission;

use comsolq_shared::connection::{Listener, home};
use engine::Engine;
use shared::log::Log;
use std::error::Error;
use std::process::ExitCode;

fn main() -> ExitCode {
    // A probe must never open the user's queue, even with the wrong build or arguments.
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let mut helper = false;
    match arguments.as_slice() {
        [] => {}
        [flag] if flag == "--version" => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        [flag] if flag == "--helper" => helper = true,
        [login, role] if login == "--login" && role == "--helper" && comsolq_shared::starting::installed(&home()) => {
            helper = true;
        }
        [flag] if flag == "--describe" => {
            return match settings::describe(std::io::stdout().lock()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            };
        }
        [flag] if flag == "--login" && comsolq_shared::starting::installed(&home()) => {}
        #[cfg(all(windows, feature = "restart-probe"))]
        [flag, folder, bin] if flag == "--restart-probe" => {
            return restart_probe::run(folder.as_ref(), bin.as_ref());
        }
        _ => return ExitCode::FAILURE,
    }
    // Validate a replay before creating a socket, database or log in the owner's home.
    #[cfg(feature = "test-lab")]
    if let Err(error) = comsolq_engine::lab::validate() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    match comsolq_engine::runs::command::replay_home() {
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
        Ok(None) if std::env::var_os("COMSOLQ_REPLAY_HELPERS").is_some() => {
            eprintln!("A replay helper mapping requires an isolated replay home.");
            return ExitCode::FAILURE;
        }
        _ => {}
    }
    let home = home();
    match run(&home, helper) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            Log::of(&home).write(&format!("Ended: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn run(home: &std::path::Path, helper: bool) -> Result<(), Box<dyn Error>> {
    // First, because it makes sure that no other engine works in this folder.
    let listener = Listener::bind(home)?;
    let log = Log::of(home);
    if helper || bridge::installed(home)? || home.join("bin/.helper").try_exists()? {
        return bridge::helper(home, listener, &log);
    }
    let engine = Engine::open(home)?;
    log.write(&format!("Started, version {}.", env!("CARGO_PKG_VERSION")));
    std::thread::scope(|scope| {
        let (end, quit) = std::sync::mpsc::channel();
        scope.spawn(|| shared::database::maintain(home, &log, quit));
        let result = engine.work(listener, &log);
        drop(end);
        result
    })?;
    log.finish();
    Ok(())
}
