//! Starting the engine in the background, for the command and for the window.

use crate::connection::{Connection, Unreachable};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, io, thread};

/// Longer than an engine ever took to open its database.
const PATIENCE: Duration = Duration::from_secs(10);

pub enum Login<'a> {
    Install { window: &'a Path, helper: bool },
    Uninstall,
    Disable,
    Start,
}

/// Login tasks always use the default home. A test home must never control the real task.
pub fn can_install(home: &Path) -> bool {
    env::var_os("COMSOLQ_HOME").is_none()
        && env::var_os("COMSOLQ_REPLAY").is_none()
        && env::var_os("COMSOLQ_REPLAY_HELPERS").is_none()
        && env::home_dir().is_some_and(|user| user.join(".comsol-runner") == home)
}

pub fn installed(home: &Path) -> bool {
    can_install(home) && home.join("bin/.installed").is_file()
}

pub fn login(home: &Path, action: Login<'_>) -> Result<(), String> {
    if !can_install(home) {
        return Err("Login changes are unavailable with COMSOLQ_HOME or replay. Use --dry-run to preview.".into());
    }
    let cli = env::current_exe().map_err(|error| error.to_string())?;
    execute(home, action, &cli, |command| {
        let output = command.output().map_err(|why| format!("Cannot run the login command. {why}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!("Login change failed ({}). {}", output.status, String::from_utf8_lossy(&output.stderr).trim()))
        }
    })
}

fn execute(
    home: &Path,
    action: Login<'_>,
    cli: &Path,
    run: impl FnOnce(&mut Command) -> Result<(), String>,
) -> Result<(), String> {
    let mut command = native()?;
    let name = match action {
        Login::Install { window, helper } => {
            command.env("RUNNER_WINDOW", window);
            if helper {
                if !cfg!(target_os = "macos") {
                    return Err("Automatic helper installation requires a Mac.".into());
                }
                "install-helper"
            } else {
                "install"
            }
        }
        Login::Disable => "disable",
        Login::Start => "start",
        Login::Uninstall => "uninstall",
    };
    run(command
        .env("RUNNER_ACTION", name)
        .env("RUNNER_HOME", home)
        .env("RUNNER_CLI", cli)
        .env("RUNNER_PID", std::process::id().to_string())
        .stdin(Stdio::null()))
}

#[cfg(windows)]
fn native() -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    let system = env::var_os("SystemRoot").ok_or("Windows did not name its system folder.")?;
    let mut cmd = Command::new(std::path::PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    cmd.creation_flags(0x0800_0000).args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        include_str!("../../../tools/login.ps1"),
    ]);
    Ok(cmd)
}

#[cfg(target_os = "macos")]
fn native() -> Result<Command, String> {
    let mut cmd = Command::new("/bin/zsh");
    cmd.args(["-f", "-c", include_str!("../../../tools/login.zsh")]);
    Ok(cmd)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn native() -> Result<Command, String> {
    Err("Login support requires Windows or macOS.".into())
}

/// Start through the system after installation, or from the same build folder during development.
pub fn start(home: &Path) -> Result<(), String> {
    match Connection::open(home) {
        Ok(_) => return Ok(()),
        Err(Unreachable::NotRunning) => {}
        Err(error) => return Err(error.to_string()),
    }
    #[cfg(windows)]
    keep_pipes_to_ourselves();
    let mut child = if installed(home) {
        login(home, Login::Start)?;
        None
    } else {
        Some(
            background()
                .and_then(|mut engine| engine.spawn())
                .map_err(|error| format!("The engine could not be started: {error}."))?,
        )
    };
    let from = Instant::now();
    while from.elapsed() < PATIENCE {
        match Connection::open(home) {
            Err(Unreachable::NotRunning) => {}
            Err(other) => return Err(other.to_string()),
            Ok(_) => return Ok(()),
        }
        if child.as_mut().is_some_and(|process| matches!(process.try_wait(), Ok(Some(_)))) {
            return Err(format!(
                "The engine ended at once. Its last words are in {}.",
                home.join("engine.log").display()
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("The engine was started but does not answer.".into())
}

/// It goes on when the program that started it ends.
fn background() -> io::Result<Command> {
    let program = env::current_exe()?.with_file_name(format!("comsolq-engine{}", env::consts::EXE_SUFFIX));
    let mut engine = Command::new(program);
    engine.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        engine.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        engine.process_group(0);
    }
    Ok(engine)
}

/// A program on Windows gets every handle of its parent that is marked for it. The engine would keep the pipe open
/// through which somebody reads the output of `comsolq engine start`, and they would wait until the engine ends.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the standard library can start a program without them, but not in a stable version yet"
)]
fn keep_pipes_to_ourselves() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    for handle in [io::stdin().as_raw_handle(), io::stdout().as_raw_handle(), io::stderr().as_raw_handle()] {
        // SAFETY: the handle belongs to this process, and only a mark on it changes. A window has none, and then
        // the call does nothing.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn first_helper_install_uses_only_the_mac_login_action() {
        let home = env::temp_dir().join("helper test");
        let action = Login::Install { window: &home, helper: true };
        let mut called = false;
        let result = execute(&home, action, &home.join("comsolq"), |command| {
            called = true;
            assert!(command.get_envs().any(|(key, value)| {
                key == "RUNNER_ACTION" && value == Some(std::ffi::OsStr::new("install-helper"))
            }));
            assert!(command.get_args().last().unwrap().to_string_lossy().contains(r#""--login", "--helper""#));
            Ok(())
        });
        assert_eq!(called, cfg!(target_os = "macos"));
        assert_eq!(result.is_ok(), cfg!(target_os = "macos"));
    }

    #[test]
    fn login_commands_keep_user_paths_out_of_the_script() {
        let home = env::temp_dir().join("test runner & '$");
        assert!(!can_install(&home));
        let cli = home.join("comsolq");
        let window = home.join("a & b");
        for (action, verb) in [
            (Login::Install { window: &window, helper: false }, "install"),
            (Login::Uninstall, "uninstall"),
            (Login::Start, "start"),
            (Login::Disable, "disable"),
        ] {
            let mut called = false;
            execute(&home, action, &cli, |command| {
                called = true;
                let env = command.get_envs().collect::<std::collections::HashMap<_, _>>();
                let field = |name: &str| env[std::ffi::OsStr::new(name)].unwrap();
                assert_eq!(field("RUNNER_CLI"), cli.as_os_str());
                assert_eq!(field("RUNNER_HOME"), home.as_os_str());
                assert_eq!(field("RUNNER_ACTION"), verb);
                if verb == "install" {
                    assert_eq!(field("RUNNER_WINDOW"), window.as_os_str());
                }
                let script = command.get_args().last().unwrap().to_string_lossy();
                assert!(script.contains(verb));
                assert!(!script.contains("test runner"));
                Ok(())
            })
            .unwrap();
            assert!(called);
        }
    }
}
