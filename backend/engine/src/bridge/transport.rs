//! Test homes have no SSH fallback, including during registration and address changes.

use crate::settings::probe;
use crate::shared::Result;
use comsolq_engine::relay::Peer;
use comsolq_engine::runs::{command, worker};
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
        let mut cmd = Command::new(python);
        cmd.arg("-I").arg(env::current_exe()?.with_file_name("link.py"));
        return Ok((cmd, command::replay_home()?.is_some()));
    }
    let mapping = env::var_os("COMSOLQ_REPLAY_HELPERS");
    if let Some(root) = command::replay_home()? {
        let map =
            mapping.and_then(|text| text.into_string().ok()).ok_or("Set COMSOLQ_REPLAY_HELPERS for this test.")?;
        let home = mapped(&root, name, &map)?;
        let cli = env::current_exe()?.with_file_name(format!("comsolq{}", env::consts::EXE_SUFFIX));
        let mut cmd = Command::new(cli);
        cmd.arg("bridge").env("COMSOLQ_HOME", home).env_remove("COMSOLQ_REPLAY_HELPERS");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        return Ok((cmd, true));
    }
    if env::var_os("COMSOLQ_HOME").is_some() || mapping.is_some() {
        return Err("SSH is disabled for test homes and replay mappings.".into());
    }
    Ok((probe::command(name)?, false))
}

pub(super) fn connect(
    address: &str,
    callback: impl Fn(&Peer, &str, Value) -> std::result::Result<Value, String> + Send + Sync + 'static,
) -> Result<Peer> {
    let (mut command, replay) = route(address)?;
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let reader = child.stdout.take().expect("piped stdout");
    let writer = child.stdin.take().expect("piped stdin");
    Ok(Peer::connect(reader, writer, replay, callback, move || {
        let _ = child.kill();
        let _ = child.wait();
    })?)
}
