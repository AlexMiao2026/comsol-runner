//! A fresh sibling directory becomes visible under the requested name in one rename.

use super::manifest::{Stamp, leaf, local, measure, open};
use super::{
    CHUNK, Cursor, Manifest,
    cache::{self, InputCache},
    token,
};
use crate::runs::worker::{check_folder, identity};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

type Id = (u64, u64, u64);

fn folder_id(path: &Path) -> io::Result<Id> {
    check_folder(path)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW);
    }
    let (volume, index, _) = identity(&options.open(path)?)?;
    // On Unix the link count of a directory changes as we add subdirectories.
    Ok((volume, index, 0))
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "MoveFileW refuses to replace a destination that appeared during staging")]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: Both buffers contain terminated paths and stay alive throughout the call.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?;
    Ok(())
}

pub(super) struct Stage {
    pub cursor: Cursor,
    pub(super) cache: Option<(InputCache, u64)>,
    parent: Id,
    destination: PathBuf,
    root: PathBuf,
    folders: BTreeMap<PathBuf, Id>,
    files: Vec<(PathBuf, Id)>,
    completed: Vec<Stamp>,
    pending: Option<File>,
    published: bool,
}

impl Stage {
    pub fn new(destination: &Path) -> io::Result<Self> {
        if !destination.file_name().and_then(|s| s.to_str()).is_some_and(leaf) {
            return Err(io::Error::other("Choose a new transfer folder."));
        }
        let parent = destination.parent().ok_or_else(|| io::Error::other("Missing transfer parent."))?;
        let id = folder_id(parent)?;
        match destination.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(_) => return Err(io::Error::other("The transfer destination already exists.")),
        }
        let root = parent.join(format!(".transfer-{}", token()?));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&root)?;
        }
        #[cfg(windows)]
        fs::create_dir(&root)?;
        let folders = BTreeMap::from([(root.clone(), folder_id(&root)?)]);
        Ok(Self {
            cursor: Cursor::default(),
            cache: None,
            parent: id,
            destination: destination.into(),
            root,
            folders,
            files: vec![],
            completed: vec![],
            pending: None,
            published: false,
        })
    }

    fn check_folder(&self, path: &Path) -> io::Result<()> {
        if self.folders.get(path) != Some(&folder_id(path)?) {
            return Err(io::Error::other("A staging folder changed."));
        }
        Ok(())
    }

    fn start(&mut self, name: &str) -> io::Result<()> {
        self.check_folder(&self.root)?;
        let path = local(&self.root, name);
        let mut dir = self.root.clone();
        for part in name.split('/').take(name.matches('/').count()) {
            dir.push(part);
            if !self.folders.contains_key(&dir) {
                fs::create_dir(&dir)?;
                self.folders.insert(dir.clone(), folder_id(&dir)?);
            } else {
                self.check_folder(&dir)?;
            }
        }
        let file = File::create_new(&path)?;
        self.files.push((path, identity(&file)?));
        self.pending = Some(file);
        Ok(())
    }

    pub fn write(&mut self, files: &Manifest, cursor: Cursor, data: &[u8]) -> io::Result<()> {
        let entry = files.get(cursor.index).ok_or_else(|| io::Error::other("Unknown transfer file."))?;
        if cursor != self.cursor || self.published || (entry.bytes - self.cursor.offset).min(CHUNK) != data.len() as u64
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Unexpected transfer block."));
        }
        if cursor.offset == 0 {
            self.start(&entry.path)?;
        }
        let current = self.pending.as_mut().ok_or_else(|| io::Error::other("The staged file is missing."))?;
        current.write_all(data)?;
        self.cursor.offset += data.len() as u64;
        if self.cursor.offset == entry.bytes {
            current.sync_all()?;
            self.pending = None;
            let (path, id) = &self.files[cursor.index];
            let saved = open(path)?;
            let stamp = Stamp::of(&saved)?;
            // Hash the actual staged file, including blocks written before reconnecting.
            let cache = self.cache.as_ref().filter(|_| cache::eligible(entry));
            let mut copy = cache.map(|_| Vec::with_capacity(entry.bytes as usize));
            if identity(&saved)? != *id || measure(&self.root, entry.path.clone(), copy.as_mut())? != *entry {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("The size or checksum of {} does not match.", entry.path),
                ));
            }
            if let (Some((cache, epoch)), Some(bytes)) = (cache, copy) {
                cache.remember(*epoch, &entry.sha256, bytes);
            }
            self.completed.push(stamp);
            self.cursor = Cursor { index: cursor.index + 1, offset: 0 };
        }
        Ok(())
    }

    fn check_ready(&self, files: &Manifest) -> io::Result<()> {
        if self.completed.len() != files.len() || self.files.len() != files.len() {
            return Err(io::Error::other("The transfer is incomplete."));
        }
        let mut count = 0;
        for dir in self.folders.keys() {
            self.check_folder(dir)?;
            for item in fs::read_dir(dir)? {
                item?;
                count += 1;
            }
        }
        if count != self.folders.len() - 1 + files.len() {
            return Err(io::Error::other("An unexpected file appeared in the staging folder."));
        }
        for ((path, _), expected) in self.files.iter().zip(&self.completed) {
            if Stamp::of(&open(path)?)? != *expected {
                return Err(io::Error::other("A staged file changed."));
            }
        }
        if folder_id(self.root.parent().unwrap())? != self.parent {
            return Err(io::Error::other("The destination folder changed."));
        }
        Ok(())
    }

    pub fn commit(&mut self, files: &Manifest) -> io::Result<()> {
        if self.published {
            return Ok(());
        }
        let mut delays = [5, 10, 20, 40, 80].into_iter();
        loop {
            self.check_ready(files)?;
            let Err(error) = publish(&self.root, &self.destination) else { break };
            // Windows denies a directory rename while a reader has a child open.
            // Recheck the entire stage after each wait before trying the same no-replace move.
            if cfg!(windows)
                && error.kind() == io::ErrorKind::PermissionDenied
                && let Some(ms) = delays.next()
            {
                std::thread::sleep(std::time::Duration::from_millis(ms));
                continue;
            }
            return Err(io::Error::new(error.kind(), format!("Cannot publish the transferred files. {error}")));
        }
        self.published = true;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.published || self.check_folder(&self.root).is_err() {
            return;
        }
        self.pending = None;
        // Never follow a replacement or recursively remove content we did not create.
        for (path, id) in &self.files {
            if open(path).and_then(|f| identity(&f)).ok().as_ref() == Some(id) {
                let _ = fs::remove_file(path);
            }
        }
        for dir in self.folders.keys().rev() {
            if self.check_folder(dir).is_ok() {
                let _ = fs::remove_dir(dir);
            }
        }
    }
}
