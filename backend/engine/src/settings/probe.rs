//! A read-only hardware check and the SSH options shared with first-time setup.

pub(super) mod provision;

use super::{Computer, computer};
use crate::shared::{Result, job_folder};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Description {
    pub system: String,
    pub chip: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub core_groups: Vec<comsolq_shared::settings::CoreGroup>,
    pub cores: u32,
    pub memory_mb: u32,
    pub gpu: Option<(String, u32)>,
    pub comsol: String,
    pub version: String,
    pub folder: String,
}

pub(super) fn local() -> Result<Description> {
    Ok(description(&Computer::read()?))
}

pub(crate) fn description(computer: &Computer) -> Description {
    let (comsol, version) =
        computer.comsol.as_ref().map(|c| (c.folder.display().to_string(), c.version.clone())).unwrap_or_default();
    Description {
        system: computer::system(),
        chip: computer.chip.clone(),
        core_groups: computer.core_groups.clone(),
        cores: computer.cores,
        memory_mb: computer.memory_mb,
        gpu: computer.gpu.clone(),
        comsol,
        version,
        folder: job_folder().display().to_string(),
    }
}

pub fn describe(mut out: impl Write) -> Result<()> {
    serde_json::to_writer(&mut out, &local()?)?;
    writeln!(out)?;
    Ok(())
}

pub(crate) fn address(text: &str) -> Result<()> {
    let part = |s: &str| {
        s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let valid = text.split_once('@').map_or_else(|| part(text), |(user, host)| part(user) && part(host));
    if text.len() > 255 || !valid {
        return Err("Use an SSH name or user@host, without options or spaces.".into());
    }
    Ok(())
}

pub(crate) fn command(host: &str) -> Result<Command> {
    let mut ssh = ssh(host)?;
    ssh.args([".comsol-runner/bin/comsolq", "bridge"]);
    Ok(ssh)
}

fn ssh(host: &str) -> Result<Command> {
    address(host)?;
    #[cfg(windows)]
    let mut ssh = {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let root = std::env::var_os("SystemRoot").ok_or("Cannot locate the Windows SSH client.")?;
        let mut cmd = Command::new(std::path::PathBuf::from(root).join("System32/OpenSSH/ssh.exe"));
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    };
    #[cfg(unix)]
    let mut ssh = Command::new("/usr/bin/ssh");
    ssh.args([
        "-T",
        "-a",
        "-x",
        "-oBatchMode=yes",
        "-oControlMaster=no",
        "-oControlPath=none",
        "-oStrictHostKeyChecking=yes",
        "-oUpdateHostKeys=no",
        "-oClearAllForwardings=yes",
        "-oPermitLocalCommand=no",
        "-oConnectTimeout=8",
        "-oServerAliveInterval=15",
        "-oServerAliveCountMax=3",
        "--",
        host,
    ]);
    Ok(ssh)
}

pub(crate) fn validate(info: &Description) -> Result<()> {
    let valid = |s: &str| !s.trim().is_empty() && !s.chars().any(char::is_control);
    if !info.core_groups.is_empty()
        && (info.core_groups.iter().any(|g| !valid(&g.name) || g.cores == 0 || g.threads < g.cores)
            || info.core_groups.iter().map(|g| u64::from(g.cores)).sum::<u64>() != u64::from(info.cores))
    {
        return Err("Invalid CPU layout from the runner.".into());
    }
    if info.cores == 0
        || info.memory_mb < 1024
        || !valid(&info.system)
        || !valid(&info.chip)
        || info.gpu.as_ref().is_some_and(|(name, mb)| !valid(name) || *mb == 0)
        || info.comsol.is_empty() != info.version.is_empty()
        || (!info.version.is_empty() && !valid(&info.version))
    {
        return Err("Invalid hardware or COMSOL information from the runner.".into());
    }
    super::paths::remote(&info.system, &info.folder)?;
    if !info.comsol.is_empty() {
        super::paths::remote(&info.system, &info.comsol)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_checked_destination_and_a_fixed_remote_command() -> Result<()> {
        for bad in ["", "-v", "-oProxyCommand=x", "host;cmd", "user@-v", "a@b@c", "x y", "x\ny", "host/../", "$(x)"] {
            assert!(command(bad).is_err());
        }
        let host = "user@lab-pc";
        let cmd = command(host)?;
        let args: Vec<_> = cmd.get_args().map(|v| v.to_str().unwrap()).collect();
        assert!(args.contains(&"-oBatchMode=yes") && args.contains(&"-oStrictHostKeyChecking=yes"));
        assert!(args.contains(&"-oControlMaster=no") && args.contains(&"-oControlPath=none"));
        assert!(args.ends_with(&["--", host, ".comsol-runner/bin/comsolq", "bridge"]));
        let reply: Description = serde_json::from_slice(
            br#"{"system":"macOS 27","chip":"CPU","cores":12,"memoryMb":32768,"gpu":null,
                  "comsol":"/Applications/COMSOL64/Multiphysics","version":"6.4","folder":"/jobs"}"#,
        )?;
        validate(&reply)?;
        assert_eq!(reply.cores, 12);
        let mut bad = reply;
        bad.cores = 0;
        assert!(validate(&bad).is_err());
        Ok(())
    }
}
