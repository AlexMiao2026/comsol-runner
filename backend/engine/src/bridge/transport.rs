//! Test homes have no SSH fallback, including during registration and address changes.

use crate::settings::probe;
use crate::shared::Result;
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::{command, worker};
use comsolq_shared::settings::{Control, Pin};
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(super) fn mapped(root: &Path, name: &str, json: &str) -> Result<PathBuf> {
    let entries: HashMap<String, PathBuf> = serde_json::from_str(json)?;
    let folder = entries.get(name).ok_or("This SSH name has no local replay helper.")?;
    // In particular, reject UNC paths before even asking the OS if they exist.
    worker::check_folder(folder)?;
    let home = folder.canonicalize()?;
    let temp = env::temp_dir().canonicalize()?;
    if !home.starts_with(&temp) || home.starts_with(root) || root.starts_with(&home) {
        return Err("A replay helper needs a separate temporary home.".into());
    }
    worker::check_folder(&home.join("bridge"))?;
    let pin = super::helper::read_pin(&home)?;
    if !pin.replay {
        return Err("This helper does not run in replay mode.".into());
    }
    // Windows AF_UNIX needs the same ordinary DOS path as the listener.
    Ok(folder.clone())
}

fn local_bridge(program: PathBuf) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    cmd.stderr(Stdio::null());
    cmd
}

fn route(name: &str) -> Result<(Command, bool)> {
    probe::address(name)?;
    #[cfg(feature = "test-lab")]
    if comsolq_engine::lab::enabled() {
        comsolq_engine::lab::validate()?;
        if name != "lab" || !comsolq_shared::connection::home().ends_with("q") {
            return Err("Only the queue may connect to the test helper.".into());
        }
        let python = PathBuf::from(env::var_os("COMSOLQ_LAB_PYTHON").ok_or("Missing test driver.")?);
        if !python.is_absolute() {
            return Err("Use an absolute path to the test driver.".into());
        }
        let mut cmd = local_bridge(python);
        // The private engine already writes stderr to the lab log, outside the protocol pipes.
        cmd.stderr(Stdio::inherit());
        cmd.arg("-I").arg(env::current_exe()?.with_file_name("link.py"));
        return Ok((cmd, command::replay_home()?.is_some()));
    }
    let mapping = env::var_os("COMSOLQ_REPLAY_HELPERS");
    if let Some(root) = command::replay_home()? {
        let map =
            mapping.and_then(|text| text.into_string().ok()).ok_or("Set COMSOLQ_REPLAY_HELPERS for this test.")?;
        let home = mapped(&root, name, &map)?;
        let cli = env::current_exe()?.with_file_name(format!("comsolq{}", env::consts::EXE_SUFFIX));
        let mut cmd = local_bridge(cli);
        cmd.arg("bridge").env("COMSOLQ_HOME", home).env_remove("COMSOLQ_REPLAY_HELPERS");
        return Ok((cmd, true));
    }
    if env::var_os("COMSOLQ_HOME").is_some() || mapping.is_some() {
        return Err("SSH is disabled for test homes and replay mappings.".into());
    }
    let mut ssh = probe::command(name)?;
    ssh.stderr(Stdio::null());
    Ok((ssh, false))
}

pub(super) fn connect(
    address: &str,
    callback: impl Fn(&Peer, &str, Value) -> std::result::Result<Value, String> + Send + Sync + 'static,
) -> Result<Peer> {
    let (mut command, replay) = route(address)?;
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let reader = child.stdout.take().expect("piped stdout");
    let writer = child.stdin.take().expect("piped stdin");
    Ok(Peer::connect(reader, writer, replay, callback, move || {
        let _ = child.kill();
        let _ = child.wait();
    })?)
}

/// The same route as the data link, including its isolation and SSH restrictions.
/// Only the attached queue can get the token needed to stop a live helper.
pub(super) fn control(address: &str, pin: &Pin, stop: Option<String>) -> Result<()> {
    let (mut command, replay) = route(address)?;
    if pin.replay != replay {
        return Err("Wrong helper mode.".into());
    }
    let input = serde_json::to_vec(&Control { pin: pin.clone(), stop })?;
    let mut child = command.arg("--helper-control").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap().take(8);
    let (send, reply) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let sent = stdin.write_all(&input);
        drop(stdin);
        let mut output = Vec::new();
        if sent.is_ok() && stdout.read_to_end(&mut output).is_ok() {
            let _ = send.send(output);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success()
                    && reply
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .is_ok_and(|output| output == b"ok\n")
                {
                    return Ok(());
                }
                return Err("The registered helper did not confirm the request.".into());
            }
            Ok(None) if Instant::now() < deadline => std::thread::park_timeout(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Timed out waiting for the helper.".into());
            }
        }
    }
}
