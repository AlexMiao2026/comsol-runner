//! A database name is never an instruction to follow a link or to replace a file.

use crate::shared::Result;
use comsolq_engine::runs::worker::{identity, open_regular};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

pub(super) fn relative(name: &str) -> Result<()> {
    if name.split('/').any(|part| {
        matches!(part, "" | "." | "..")
            || part.ends_with(['.', ' '])
            || part.contains([':', '\\'])
            || part.chars().any(char::is_control)
    }) {
        return Err(format!("Invalid file in the job folder: {name}.").into());
    }
    Ok(())
}

fn linked(info: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(unix)]
    {
        info.is_symlink()
    }
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Ok(info) if linked(&info) => Err(format!("Cannot follow a link at {}.", path.display()).into()),
        Ok(info) => Ok(Some(info)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot check {}: {error}", path.display()).into()),
    }
}

/// Walk from the root down. Even checking the leaf first could follow a junction above it.
pub(super) fn directory(path: &Path) -> Result<&Path> {
    if !path.is_absolute() || path.components().any(|part| matches!(part, Component::ParentDir)) {
        return Err(format!("Use an absolute folder without '..': {}.", path.display()).into());
    }
    #[cfg(windows)]
    for part in path.components() {
        match part {
            Component::Prefix(p)
                if !matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)) =>
            {
                return Err("Choose a local folder.".into());
            }
            Component::Normal(name) => relative(name.to_str().ok_or("Invalid folder name.")?)?,
            _ => {}
        }
    }
    let mut existing = None;
    for parent in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        // A bare drive prefix is relative to the drive's current directory.
        if !parent.is_absolute() {
            continue;
        }
        match metadata(parent)? {
            Some(info) if info.is_dir() => existing = Some(parent),
            Some(_) => return Err(format!("{} is not a folder.", parent.display()).into()),
            None => break,
        }
    }
    existing.ok_or_else(|| "The folder has no accessible root.".into())
}

pub(super) fn parent(path: &Path) -> Result<&Path> {
    path.parent().ok_or_else(|| "Missing parent folder.".into())
}

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
pub(super) struct Stamp {
    volume: u64,
    index: u64,
    pub bytes: u64,
    modified: SystemTime,
}

impl Stamp {
    pub fn same_file(self, other: Self) -> bool {
        self.volume == other.volume && self.index == other.index
    }
}

pub(super) fn open(path: &Path) -> Result<Option<(File, Stamp)>> {
    let folder = parent(path)?;
    if directory(folder)? != folder {
        return Ok(None);
    }
    let file = match open_regular(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Cannot read {}: {error}", path.display()).into()),
    };
    let info = file.metadata()?;
    let (volume, index, _) = identity(&file)?;
    Ok(Some((file, Stamp { volume, index, bytes: info.len(), modified: info.modified()? })))
}

pub(super) fn check(path: &Path, expected: Option<Stamp>) -> Result<()> {
    if open(path)?.map(|(_, stamp)| stamp) != expected {
        return Err(format!("{} changed. Check it and try again.", path.display()).into());
    }
    Ok(())
}

pub(super) fn digest(mut source: File, mut dest: impl Write) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0; 128 * 1024];
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buf[..n]);
        dest.write_all(&buf[..n])?;
    }
}

/// Neither rename nor copy has portable no-clobber semantics. Both paths are on one volume.
fn transfer(from: &Path, to: &Path, stamp: Stamp) -> Result<()> {
    check(from, Some(stamp))?;
    check(to, None)?;
    fs::hard_link(from, to).map_err(|error| format!("Cannot move {} to {}: {error}", from.display(), to.display()))?;
    if let Err(error) = fs::remove_file(from) {
        fs::remove_file(to)?;
        return Err(error.into());
    }
    Ok(())
}

/// The caller keeps this guard until SQLite has committed, including for a history undo.
#[derive(Default)]
pub struct Restored {
    moves: Vec<(PathBuf, PathBuf, Stamp)>,
    dirs: Vec<PathBuf>,
    backups: Vec<(PathBuf, Stamp)>,
}

impl Restored {
    pub(super) fn move_file(&mut self, from: &Path, to: &Path, stamp: Stamp) -> Result<()> {
        let folder = parent(to)?;
        let existing = directory(folder)?;
        let mut next = existing.to_owned();
        for part in folder.strip_prefix(existing)?.components() {
            next.push(part);
            fs::create_dir(&next)?;
            self.dirs.push(next.clone());
        }
        transfer(from, to, stamp)?;
        self.moves.push((from.to_owned(), to.to_owned(), stamp));
        Ok(())
    }

    pub(super) fn backup(&mut self, path: &Path, stamp: Stamp) -> Result<()> {
        check(path, Some(stamp))?;
        let temp = tempfile::Builder::new().prefix(".previous-").tempfile_in(parent(path)?)?;
        let backup = temp.path().to_owned();
        temp.close()?;
        self.move_file(path, &backup, stamp)?;
        self.backups.push((backup, stamp));
        Ok(())
    }

    pub fn commit(mut self) {
        self.moves.clear();
        self.dirs.clear();
        for (backup, stamp) in self.backups.drain(..) {
            if check(&backup, Some(stamp)).is_ok() {
                let _ = fs::remove_file(backup);
            }
        }
    }
}

impl Drop for Restored {
    fn drop(&mut self) {
        for (from, to, stamp) in self.moves.drain(..).rev() {
            let _ = transfer(&to, &from, stamp);
        }
        for dir in self.dirs.drain(..).rev() {
            if directory(&dir).is_ok() {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}
