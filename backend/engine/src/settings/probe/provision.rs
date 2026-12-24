//! One optional, alias-specific Mac package. No setup during startup, replay or an ordinary probe.

use super::ssh;
use crate::shared::Result;
use comsolq_engine::runs::worker;
use comsolq_shared::{connection, starting};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const BOOTSTRAP: &str = include_str!("../../../../../tools/package_helper.py");
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(180);
const UNCERTAIN: &str = "The Mac did not confirm setup. Check its runner folder and login service before trying again.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u8,
    version: String,
    arch: String,
    files: [(u64, String); 7],
}

fn alias(host: &str) -> bool {
    if super::address(host).is_err() || host.contains('@') || host.ends_with('.') || host.len() > 244 {
        return false;
    }
    let stem = host.split('.').next().unwrap().to_ascii_uppercase();
    !matches!(stem.as_str(), "AUX" | "PRN" | "CON" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn verify(input: impl Read) -> Result<()> {
    let mut reader = BufReader::new(input);
    let mut header = Vec::new();
    reader.by_ref().take(2049).read_until(b'\n', &mut header)?;
    if header.len() > 2048 || !header.ends_with(b"\n") {
        return Err("Invalid helper package header.".into());
    }
    let meta: Manifest = serde_json::from_slice(&header)?;
    if meta.format != 1
        || meta.version != env!("CARGO_PKG_VERSION")
        || !matches!(meta.arch.as_str(), "arm64" | "x86_64")
    {
        return Err("Build a native Mac helper at the same version as the queue.".into());
    }
    let mut remaining = MAX_BYTES - header.len() as u64;
    for (size, digest) in meta.files {
        if size == 0 || size > remaining {
            return Err("Invalid file size in the Mac helper package.".into());
        }
        let mut hash = Sha256::new();
        if io::copy(&mut reader.by_ref().take(size), &mut hash)? != size || format!("{:x}", hash.finalize()) != digest {
            return Err("A file in the Mac helper package failed its checksum.".into());
        }
        remaining -= size;
    }
    if !reader.fill_buf()?.is_empty() {
        return Err("Unexpected data after the Mac helper package.".into());
    }
    Ok(())
}

#[cfg(unix)]
fn owned(file: &File, home: &Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if meta.uid() != home.metadata()?.uid() || meta.mode() & 0o022 != 0 {
        return Err("Use private helper packages owned by the queue owner.".into());
    }
    Ok(())
}

fn package(home: &Path, host: &str) -> Result<Option<File>> {
    if !alias(host) {
        return Ok(None);
    }
    let folder = home.join("helpers");
    match worker::check_folder(&folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    }
    let file = match worker::open_regular(&folder.join(format!("{host}.cqh"))) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let checksum = worker::open_regular(&folder.join(format!("{host}.cqh.sha256")))?;
    #[cfg(unix)]
    for item in [&file, &checksum, &File::open(&folder)?] {
        owned(item, home)?;
    }
    if file.metadata()?.len() > MAX_BYTES || checksum.metadata()?.len() > 66 {
        return Err("The Mac helper package or checksum is too large.".into());
    }
    let mut expected = String::new();
    checksum.take(67).read_to_string(&mut expected)?;
    // Send exactly what was approved, even if the operator replaces the package during setup.
    let mut staged = tempfile::tempfile()?;
    let mut hash = Sha256::new();
    let mut reader = BufReader::new(file.take(MAX_BYTES + 1));
    while !reader.fill_buf()?.is_empty() {
        let bytes = reader.buffer();
        staged.write_all(bytes)?;
        hash.update(bytes);
        reader.consume(bytes.len());
    }
    if staged.stream_position()? > MAX_BYTES || expected.trim_end() != format!("{:x}", hash.finalize()) {
        return Err("The Mac helper package failed its checksum.".into());
    }
    staged.rewind()?;
    verify(&staged)?;
    staged.rewind()?;
    Ok(Some(staged))
}

fn bootstrap(host: &str) -> Result<Command> {
    let mut command = ssh(host)?;
    // Both the source and version are part of this build. The alias is only an SSH argument.
    let script = BOOTSTRAP.replace("\r\n", "\n").replace('\'', "'\\''");
    command.arg(format!(
        "test \"$(/usr/bin/uname -s)\" = Darwin || exit 40; \
         /usr/bin/xcode-select -p >/dev/null 2>&1 || exit 44; \
         exec /usr/bin/python3 -I -S -c '{script}' receive '{}'",
        env!("CARGO_PKG_VERSION")
    ));
    Ok(command)
}

fn confirm(code: Option<i32>, output: &[u8]) -> Result<()> {
    match code {
        Some(0) if output == b"helper-ready\n" => Ok(()),
        Some(40) => Err("Automatic setup needs a Mac without test or replay settings.".into()),
        Some(41) => Err("The Mac needs a private home with no previous runner or jobs folder.".into()),
        Some(42) => Err("Check the Mac package signature, architecture, version and checksums.".into()),
        Some(43) => Err("Check the Mac login service and runner folder. Sign in on the Mac before adding it.".into()),
        Some(44) => Err("Install the Xcode Command Line Tools on the Mac before adding it.".into()),
        _ => Err(UNCERTAIN.into()),
    }
}

fn run(mut command: Command, package: File) -> Result<()> {
    // SSH accepts a regular file as input. stderr may include personal data. Never log or forward it.
    let mut child = command.stdin(package).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let started = Instant::now();
    let mut stdout = child.stdout.take().unwrap().take(64);
    let (reply, received) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut output = Vec::new();
        if stdout.read_to_end(&mut output).is_ok() {
            let _ = reply.send(output);
        }
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::park_timeout(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(UNCERTAIN.into());
            }
        }
    };
    let output = received.recv_timeout(TIMEOUT.saturating_sub(started.elapsed())).map_err(|_| UNCERTAIN)?;
    confirm(status.code(), &output)
}

pub(in crate::settings) fn install(host: &str) -> Result<bool> {
    let home = connection::home();
    if !starting::can_install(&home) {
        return Ok(false);
    }
    let Some(package) = package(&home, host)? else { return Ok(false) };
    run(bootstrap(host)?, package)?;
    Ok(true)
}
