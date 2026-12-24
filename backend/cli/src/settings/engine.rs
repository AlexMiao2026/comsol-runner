//! Login belongs to the user. An offline engine still has a status and a log.

use crate::shared::{Args, Failure, Output, Runner};
use comsolq_shared::Request;
use comsolq_shared::connection::{Connection, Unreachable};
use comsolq_shared::starting::{self, Login};
use serde_json::json;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub fn engine(runner: &Runner, mut args: Args) -> Result<Output, Failure> {
    let order = args.command().unwrap_or_else(|| "status".into());
    if order == "log" {
        let count = args.number("--lines")?.unwrap_or(40);
        args.done()?;
        if !(1..=1000).contains(&count) {
            return Err(Failure::refused("Choose 1 to 1000 lines."));
        }
        let lines = log(&runner.home)?;
        let lines = &lines[lines.len().saturating_sub(count)..];
        return Ok(Output::success(if runner.json {
            json!({"home":runner.home, "lines":lines}).to_string()
        } else if lines.is_empty() {
            "The engine has written no log yet.".into()
        } else {
            lines.join("\n")
        }));
    }
    let helper = order == "install" && args.flag("--helper");
    if helper && !cfg!(target_os = "macos") {
        return Err(Failure::refused("Automatic helper installation requires a Mac."));
    }
    let window = if order == "install" { Some(window(args.value("--window")?)?) } else { None };
    args.done()?;
    if order == "status" {
        return status(runner);
    }
    let home = &runner.home;
    let installed = starting::installed(home);
    let automatic = if cfg!(windows) { "scheduled task" } else { "LaunchAgent" };
    let shortcut = if cfg!(windows) {
        "Start menu shortcut and user PATH entry"
    } else {
        "Applications link and .zprofile PATH entry"
    };
    let source = if installed { automatic } else { "build folder" };
    let plan = match order.as_str() {
        "start" => format!("Start the engine from the {source}."),
        "stop" if installed => format!("Disable the {automatic} and stop the engine. Running solves go on."),
        "stop" => "Stop the engine. Running solves go on.".into(),
        "restart" => format!("Stop the engine and start it from the {source}. Running solves go on."),
        "install" if helper => format!(
            "On a new Mac, install the helper and {} in {}. Add the {shortcut}. Register the {automatic} and start the helper.",
            window.as_ref().unwrap().display(),
            home.join("bin").display()
        ),
        "install" => format!(
            "Stop the engine if running. Copy comsolq, comsolq-engine and {} into {}. Add the {shortcut}. Register the {automatic} and start the engine.",
            window.as_ref().unwrap().display(),
            home.join("bin").display()
        ),
        "uninstall" => format!(
            "Stop the engine. Remove the {automatic}, {shortcut} and installed programs. Keep the queue and files."
        ),
        _ => return Err(Failure::refused("See comsolq help engine for the available commands.")),
    };
    if runner.context.dry_run {
        let message = format!("Preview only. {plan}");
        return Ok(Output::success(if runner.json {
            json!({"message":message, "home":home, "installed":installed, "dryRun":true, "window":window}).to_string()
        } else {
            message
        }));
    }
    if matches!(order.as_str(), "install" | "uninstall") && !starting::can_install(home) {
        return Err(Failure::refused("Use the default runner folder to change login settings. Nothing changed."));
    }
    if order == "uninstall" && !installed {
        return Err(Failure::refused("The runner is not installed. Nothing changed."));
    }
    if let Some(path) = &window {
        let engine = sibling("comsolq-engine")?;
        let app = if cfg!(windows) { path.clone() } else { path.join("Contents/MacOS/COMSOLRunner") };
        for file in [app, engine] {
            if !file.is_file() {
                return Err(Failure::refused(format!("Missing program. {}. Nothing changed.", file.display())));
            }
        }
    }
    if helper && !matches!(home.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return Err(Failure::refused("A helper needs a new runner folder. Nothing changed."));
    }
    if order != "start" && !helper {
        stop(runner, installed)?;
    }
    if let Some(path) = window {
        starting::login(home, Login::Install { window: &path, helper }).map_err(Failure::refused)?;
    }
    if order == "uninstall" {
        starting::login(home, Login::Uninstall).map_err(Failure::refused)?;
    }
    let running = !matches!(order.as_str(), "stop" | "uninstall");
    if running {
        starting::start(home).map_err(Failure::refused)?;
    }
    let message = match order.as_str() {
        "install" if helper => "Installed. The helper runs and starts at login.",
        "install" => "Installed. The engine runs and starts at login.",
        "uninstall" => "Uninstalled. The queue and job folders are still there.",
        "stop" => "The engine is stopped. Running solves go on.",
        "restart" => "The engine restarted.",
        _ => "The engine runs.",
    };
    Ok(Output::success(if runner.json {
        json!({"message":message, "home":home, "running":running, "installed":starting::installed(home)}).to_string()
    } else {
        message.into()
    }))
}

fn sibling(name: &str) -> Result<PathBuf, Failure> {
    Ok(std::env::current_exe().map_err(problem)?.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

fn window(path: Option<String>) -> Result<PathBuf, Failure> {
    if let Some(path) = path {
        return std::path::absolute(path).map_err(problem);
    }
    if cfg!(windows) {
        sibling("comsol-runner")
    } else {
        let app = sibling("COMSOL runner.app")?;
        if app.is_dir() {
            Ok(app)
        } else {
            std::path::absolute("frontend/mac/.generated/COMSOL runner.app").map_err(problem)
        }
    }
}

fn stop(runner: &Runner, installed: bool) -> Result<(), Failure> {
    let running = match Connection::open(&runner.home) {
        Ok(_) => true,
        Err(Unreachable::NotRunning) => false,
        Err(other) => return Err(other.into()),
    };
    if installed {
        starting::login(&runner.home, Login::Disable).map_err(Failure::refused)?;
    }
    if !running {
        return Ok(());
    }
    runner.change(Request::Quit)?;
    wait_for_exit(&runner.home)
}

// The reply can arrive before the engine has closed the database. Wait for its exclusive lock.
pub(crate) fn wait_for_exit(home: &Path) -> Result<(), Failure> {
    let lock = File::options().read(true).write(true).open(home.join("engine.lock")).map_err(problem)?;
    let (released, wait) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = lock.lock();
        drop(lock);
        let _ = released.send(result);
    });
    wait.recv_timeout(Duration::from_secs(15))
        .map_err(|_| Failure::refused("The engine has not stopped yet. See comsolq engine log."))?
        .map_err(problem)
}

fn problem(error: io::Error) -> Failure {
    Failure::refused(format!("Cannot access the engine files. {error}"))
}

fn log(home: &Path) -> Result<Vec<String>, Failure> {
    let mut lines = vec![];
    for name in ["engine.log.1", "engine.log"] {
        let path = home.join(name);
        match path.symlink_metadata() {
            Err(why) if why.kind() == io::ErrorKind::NotFound => continue,
            Err(why) => return Err(problem(why)),
            Ok(info) if !info.is_file() => return Err(Failure::refused(format!("Invalid log file. {name}"))),
            Ok(_) => {}
        }
        let mut file = File::open(path).map_err(problem)?;
        let limit = 3 * 1024 * 1024;
        let skip = file.metadata().map_err(problem)?.len().saturating_sub(limit);
        file.seek(SeekFrom::Start(skip)).map_err(problem)?;
        let mut bytes = vec![];
        file.take(limit).read_to_end(&mut bytes).map_err(problem)?;
        lines.extend(String::from_utf8_lossy(&bytes).lines().skip(usize::from(skip > 0)).map(str::to_owned));
    }
    Ok(lines)
}

fn status(runner: &Runner) -> Result<Output, Failure> {
    let (state, reason) = match runner.state() {
        Ok(state) => (Some(state), None),
        Err(error) if error.code == 5 => (None, Some(error.text)),
        Err(error) => return Err(error),
    };
    let lines = log(&runner.home)?;
    let version =
        lines.iter().rev().find_map(|line| line.get(20..)?.strip_prefix("Started, version ")?.strip_suffix('.'));
    let stopped = lines.iter().rev().find(|line| line.get(20..).is_some_and(|s| s.starts_with("Stopped.")));
    let running = state.is_some();
    let mut message = if running { "The engine runs.".to_owned() } else { "The engine is offline.".into() };
    if let Some(version) = version {
        message.push_str(&format!(" Version {version}."));
    }
    message.push_str(&format!(" Its folder is {}.", runner.home.display()));
    let mut computers = vec![];
    if let Some(state) = state {
        for machine in state.machines {
            message.push_str(&format!("\n{} is {}.", machine.name, if machine.online { "online" } else { "offline" }));
            computers.push(json!({"id":machine.id, "name":machine.name, "online":machine.online}));
        }
    } else if let Some(reason) = reason {
        message.push_str(&format!("\n{reason}"));
    }
    for entry in [stopped, lines.last().filter(|line| Some(*line) != stopped)].into_iter().flatten() {
        message.push_str(&format!("\n{entry}"));
    }
    let code = if running { 0 } else { 5 };
    let text = if runner.json {
        json!({"message":message, "code":code, "home":runner.home, "running":running, "version":version,
            "installed":starting::installed(&runner.home), "machines":computers, "lastStop":stopped, "last":lines.last()}).to_string()
    } else {
        message
    };
    Ok(Output { code, text })
}
