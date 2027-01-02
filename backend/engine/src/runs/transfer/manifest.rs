//! Only the local caller chooses the source folder and the files to share.

use super::CHUNK;
use crate::runs::worker::{check_folder, identity, open_regular};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

pub type Manifest = Vec<Entry>;

fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|n| {
                matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        })
}

pub(super) fn leaf(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.ends_with(['.', ' '])
        && !name.contains(['<', '>', ':', '"', '\\', '/', '|', '?', '*'])
        && !name.chars().any(char::is_control)
        && !device(name)
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            ".git"
                | ".ssh"
                | ".comsol-runner"
                | "runner.db"
                | "runner.db-wal"
                | "runner.db-shm"
                | "engine.sock"
                | "engine.lock"
                | "job.json"
        )
}

fn attempt_record(path: &str) -> bool {
    let Some((folder, _)) = path.rsplit_once('/') else { return false };
    let Some(folder) = folder.strip_prefix("other/") else { return false };
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let attempt = match folder.split_once('/') {
        Some((run, folder))
            if run
                .strip_prefix('J')
                .and_then(|r| r.split_once('.'))
                .is_some_and(|(job, index)| number(job) && number(index)) =>
        {
            folder
        }
        Some(_) => return false,
        None => folder,
    };
    attempt.strip_prefix("attempt-").is_some_and(number)
}

pub fn names<'a>(paths: impl Iterator<Item = &'a str>) -> Result<(), String> {
    // Check directory aliases as well as repeated files, even on a case-sensitive sender.
    let mut seen = HashMap::new();
    let mut budget = 4 * 1024 * 1024usize;
    for (i, path) in paths.enumerate() {
        budget = budget.checked_sub(path.len()).ok_or("The transfer list is too large.")?;
        if i >= 32_768 || path.len() > 1024 || path.split('/').count() > 32 {
            return Err("Too many files or a path is too long.".into());
        }
        let mut key = String::new();
        let mut end = 0;
        for part in path.split('/') {
            if !key.is_empty() {
                key.push('/');
                end += 1;
            }
            end += part.len();
            let file = end == path.len();
            let journal = matches!(part.to_ascii_lowercase().as_str(), ".process.json" | ".exports.json");
            if !leaf(part) || journal && !(file && attempt_record(path)) {
                return Err("Use a relative path without reserved names.".into());
            }
            key.extend(part.nfc().flat_map(char::to_uppercase));
            let prefix = &path[..end];
            if let Some((old, was_file)) = seen.insert(key.clone(), (prefix, file))
                && (file || was_file || old != prefix)
            {
                return Err(format!("Two transfer paths conflict at {prefix}."));
            }
            if seen.len() > 65_536 {
                return Err("Too many files and folders in the transfer.".into());
            }
        }
    }
    Ok(())
}

pub fn validate(files: &Manifest) -> Result<(), String> {
    names(files.iter().map(|f| f.path.as_str()))?;
    let mut total = 0u64;
    for f in files {
        if f.sha256.len() != 64 || !f.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
            return Err(format!("Check the SHA-256 checksum of {}.", f.path));
        }
        total = total.checked_add(f.bytes).ok_or("The transfer is too large.")?;
    }
    Ok(())
}

pub(super) fn local(root: &Path, path: &str) -> PathBuf {
    // A Windows verbatim path needs native separators.
    root.join(path.split('/').collect::<PathBuf>())
}

#[derive(PartialEq, Eq)]
pub(super) struct Stamp {
    id: (u64, u64, u64),
    bytes: u64,
    modified: SystemTime,
}

impl Stamp {
    pub(super) fn of(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self { id: identity(file)?, bytes: metadata.len(), modified: metadata.modified()? })
    }
}

pub(super) fn open(path: &Path) -> io::Result<File> {
    check_folder(path.parent().ok_or_else(|| io::Error::other("Missing transfer folder."))?)?;
    open_regular(path)
}

pub(super) fn read_stable(
    path: &Path,
    name: impl std::fmt::Display,
    read: impl FnOnce(&mut io::Take<File>) -> io::Result<u64>,
) -> io::Result<u64> {
    let file = open(path)?;
    let stamp = Stamp::of(&file)?;
    let mut source = file.take(stamp.bytes);
    let bytes = read(&mut source)?;
    // Reopen the path while holding the original handle to catch a replacement during the read.
    if bytes != stamp.bytes || stamp != Stamp::of(&open(path)?)? {
        return Err(io::Error::other(format!("{name} changed during the transfer.")));
    }
    Ok(bytes)
}

/// The caller owns the private staging directory and discards it on failure.
pub fn copy_stable(input: &Path, target: &Path) -> io::Result<()> {
    check_folder(target.parent().ok_or_else(|| io::Error::other("Missing snapshot folder."))?)?;
    read_stable(input, input.display(), |source| {
        let mut output = File::create_new(target)?;
        let bytes = io::copy(source, &mut output)?;
        output.sync_all()?;
        Ok(bytes)
    })?;
    Ok(())
}

pub(super) fn measure(root: &Path, name: String, copy: Option<&mut Vec<u8>>) -> io::Result<Entry> {
    let path = local(root, &name);
    let mut hash = Sha256::new();
    let bytes = read_stable(&path, &name, |source| {
        if let Some(bytes) = copy {
            // Limit allocation even if the staged file grew after its last write.
            let limit = bytes.capacity() as u64;
            source.take(limit).read_to_end(bytes)?;
            hash.update(bytes.as_slice());
            Ok(bytes.len() as u64)
        } else {
            io::copy(source, &mut hash)
        }
    })?;
    Ok(Entry { path: name, bytes, sha256: format!("{:x}", hash.finalize()) })
}

pub fn manifest(root: &Path, paths: Vec<String>) -> Result<Manifest, String> {
    names(paths.iter().map(String::as_str))?;
    check_folder(root).map_err(|e| e.to_string())?;
    paths.into_iter().map(|name| measure(root, name, None).map_err(|e| e.to_string())).collect()
}

/// Verify only listed files. A job folder can also contain other runs.
pub fn verify(root: &Path, files: &Manifest) -> Result<(), String> {
    validate(files)?;
    check_folder(root).map_err(|e| e.to_string())?;
    for entry in files {
        if measure(root, entry.path.clone(), None).map_err(|e| e.to_string())? != *entry {
            return Err(format!("The size or checksum of {} does not match.", entry.path));
        }
    }
    Ok(())
}

/// Pin file identities at registration without holding one open handle per file.
pub(super) struct Source(Vec<(PathBuf, Stamp)>);

impl Source {
    pub fn new(root: &Path, files: &Manifest) -> io::Result<Self> {
        check_folder(root)?;
        let mut entries = Vec::with_capacity(files.len());
        for entry in files {
            let path = local(root, &entry.path);
            let stamp = Stamp::of(&open(&path)?)?;
            if stamp.bytes != entry.bytes {
                return Err(io::Error::other(format!("The size of {} changed.", entry.path)));
            }
            entries.push((path, stamp));
        }
        Ok(Self(entries))
    }

    pub fn read(&self, index: usize, offset: u64) -> io::Result<Vec<u8>> {
        let (path, stamp) = self.0.get(index).ok_or_else(|| io::Error::other("Unknown transfer file."))?;
        if offset > stamp.bytes || offset == stamp.bytes && offset != 0 || !offset.is_multiple_of(CHUNK) {
            return Err(io::Error::other("Invalid transfer offset."));
        }
        let mut file = open(path)?;
        if Stamp::of(&file)? != *stamp {
            return Err(io::Error::other("The source file changed."));
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut data = vec![0; (stamp.bytes - offset).min(CHUNK) as usize];
        file.read_exact(&mut data)?;
        if Stamp::of(&file)? != *stamp {
            return Err(io::Error::other("The source file changed during the read."));
        }
        Ok(data)
    }
}
