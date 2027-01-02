//! Treat every entry written by the run as untrusted, including the logs.
use super::Spec;
use crate::runs::command::{BATCH_LOG, SAVED_MODEL, SCRIPT_LOG, STATUS};
use crate::runs::transfer;
use std::collections::BTreeSet;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::{Component, Path, PathBuf};

pub(super) const JOURNAL: &str = ".process.json";
pub(super) const EXPORTS: &str = ".exports.json";
pub(super) const RUNNER: &str = "runner.log";
pub(super) const USAGE: &str = "usage.csv";

/// Submission, staging and collection share a directory with the runner's own files.
pub fn reserved(name: &str) -> bool {
    [JOURNAL, EXPORTS, RUNNER, USAGE, SCRIPT_LOG, BATCH_LOG, STATUS, SAVED_MODEL, "out.mph"]
        .iter()
        .any(|r| name.eq_ignore_ascii_case(r))
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Also reject junctions and cloud placeholders.
        meta.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(unix)]
    {
        meta.is_symlink()
    }
}

/// Check from the volume root down, before opening anything inside a job.
pub fn check_folder(path: &Path) -> io::Result<()> {
    walk_folder(path, false)
}

/// Create missing job storage only below a checked parent.
pub fn ensure_folder(path: &Path) -> io::Result<()> {
    walk_folder(path, true)
}

fn walk_folder(path: &Path, create: bool) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::other("Use a full path for the job folder."));
    }
    let mut folder = PathBuf::new();
    for part in path.components() {
        folder.push(part);
        match part {
            #[cfg(windows)]
            Component::Prefix(p)
                if !matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)) =>
            {
                return Err(io::Error::other("Choose a local folder."));
            }
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(_) => {
                let info = match folder.symlink_metadata() {
                    Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                        // Two submissions can both be the first in a fresh queue.
                        if let Err(e) = fs::create_dir(&folder)
                            && e.kind() != io::ErrorKind::AlreadyExists
                        {
                            return Err(e);
                        }
                        folder.symlink_metadata()?
                    }
                    result => result?,
                };
                if info.is_dir() && !linked(&info) {
                    continue;
                }
            }
            _ => {}
        }
        return Err(io::Error::other(format!("Expected a folder without links at {}.", folder.display())));
    }
    Ok(())
}

/// Volume, file identifier and hard link count for the open file.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Stable Windows metadata does not expose the file index or hard link count")]
pub fn identity(file: &File) -> io::Result<(u64, u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: The file owns the handle. Win32 writes only to this local structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index, u64::from(info.nNumberOfLinks)))
}

#[cfg(unix)]
pub fn identity(file: &File) -> io::Result<(u64, u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let info = file.metadata()?;
    Ok((info.dev(), info.ino(), info.nlink()))
}

/// Reject reparse points, special files and hard links. Check the parent folder separately.
pub fn open_regular(path: &Path) -> io::Result<File> {
    open_checked(path, false)
}

pub(super) fn open_checked(path: &Path, append: bool) -> io::Result<File> {
    open_with_links(path, append, 1)
}

/// During a file move both names must refer to the same regular file.
pub fn open_linked_pair(first: &Path, second: &Path) -> io::Result<File> {
    let file = open_with_links(first, false, 2)?;
    let other = open_with_links(second, false, 2)?;
    if identity(&file)? != identity(&other)? {
        return Err(io::Error::other("The two names refer to different files."));
    }
    Ok(file)
}

fn open_with_links(path: &Path, append: bool, links: u64) -> io::Result<File> {
    let info = path.symlink_metadata()?;
    if !info.is_file() || linked(&info) {
        return Err(io::Error::other(format!("{} is not a regular file.", path.display())));
    }
    let mut options = File::options();
    options.read(true).append(append);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let info = file.metadata()?;
    if !info.is_file() || linked(&info) || identity(&file)?.2 != links {
        let expected = if links == 1 { "without links" } else { "with exactly two hard links" };
        return Err(io::Error::other(format!("{} must be a regular file {expected}.", path.display())));
    }
    Ok(file)
}

pub(super) fn exists(path: &Path) -> io::Result<bool> {
    match open_regular(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn leaf(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.contains(['/', '\\', ':'])
        || name.ends_with(['.', ' '])
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::other(format!("Invalid file name: {name}.")));
    }
    Ok(())
}

pub(super) fn base_job(id: &str) -> io::Result<&str> {
    let (base, run) = id.split_once('.').map_or((id, None), |(b, r)| (b, Some(r)));
    let number = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if !base.strip_prefix('J').is_some_and(number) || run.is_some_and(|r| !number(r)) {
        return Err(io::Error::other("Invalid job number."));
    }
    Ok(base)
}

impl Spec {
    pub(super) fn relative(&self, name: &str) -> String {
        if self.id.contains('.') { format!("{}/{name}", self.id) } else { name.into() }
    }

    pub(super) fn category(&self, name: &str) -> PathBuf {
        self.folder.join(name).join(self.relative(""))
    }

    pub(super) fn validate(&self) -> io::Result<()> {
        let base = base_job(&self.id)?;
        if self.folder.file_name().is_none_or(|n| n != base)
            || self.number == 0
            || self.group.is_empty()
            || self.work != self.category("other").join(format!("attempt-{}", self.number))
        {
            return Err(io::Error::other("The job number and attempt folder do not match."));
        }
        leaf(&self.class)?;
        leaf(&self.script)?;
        check_folder(&self.category("other"))?;
        check_folder(&self.folder.join("original"))?;
        for name in ["logs", "results", "model"] {
            let folder = self.folder.join(name);
            check_folder(&folder)?;
            if self.id.contains('.') {
                let dest = folder.join(&self.id);
                match fs::create_dir(&dest) {
                    Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                    _ => check_folder(&dest)?,
                }
            }
        }
        Ok(())
    }

    /// A helper and a local worker must stage exactly the same flat set. Never
    /// discover extra modules or compiled files by scanning a Python job folder.
    pub(super) fn python_inputs(&self) -> io::Result<Option<BTreeSet<String>>> {
        if self.python.is_some() != comsolq_shared::python::is_script(&self.script) {
            return Err(io::Error::other("The script and its runtime do not match."));
        }
        let Some(job) = &self.python else { return Ok(None) };
        job.validate().map_err(io::Error::other)?;
        if self.class != self.script
            || self.patterns != job.outputs
            || self.kind != "sweep"
            || self.study.is_some()
            || self.java_io
            || self.gpu
            || self.gpu_able
            || self.keep_model
        {
            return Err(io::Error::other("Check the Python script, declared results and run settings."));
        }
        let names = std::iter::once(&self.script).chain(&job.inputs);
        transfer::names(names.clone().map(String::as_str)).map_err(io::Error::other)?;
        for name in names.clone() {
            leaf(name)?;
            if reserved(name) {
                return Err(io::Error::other(format!("{name} is reserved by the runner.")));
            }
        }
        let names: BTreeSet<_> = names.cloned().collect();
        let originals = self.python_originals.iter().map(|entry| entry.path.strip_prefix("original/"));
        if !originals.eq(names.iter().map(|name| Some(name.as_str()))) {
            return Err(io::Error::other("The saved Python inputs do not match the declared files."));
        }
        Ok(Some(names))
    }

    pub(super) fn inputs(&self) -> io::Result<BTreeSet<String>> {
        if let Some(names) = self.python_inputs()? {
            if self.resume.is_none() {
                let original = self.folder.join("original");
                for name in &names {
                    transfer::copy_stable(&original.join(name), &self.work.join(name))?;
                }
                // Verify the private copies that Python will actually open.
                let staged = names
                    .iter()
                    .zip(&self.python_originals)
                    .map(|(name, entry)| transfer::Entry {
                        path: name.clone(),
                        bytes: entry.bytes,
                        sha256: entry.sha256.clone(),
                    })
                    .collect();
                transfer::verify(&self.work, &staged).map_err(io::Error::other)?;
            }
            return Ok(names);
        }
        inputs(
            &self.folder.join("original"),
            &self.category("other"),
            &self.class,
            &self.script,
            self.resume.is_none().then_some(self.work.as_path()),
        )
    }

    pub(super) fn discard_inputs(&self, inputs: &BTreeSet<String>) -> io::Result<()> {
        check_folder(&self.work)?;
        for name in inputs {
            let path = self.work.join(name);
            if exists(&path)? {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

pub(super) fn inputs(
    original: &Path,
    compiled: &Path,
    class: &str,
    script: &str,
    work: Option<&Path>,
) -> io::Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for (folder, classes) in [(original, false), (compiled, true)] {
        for item in fs::read_dir(folder)? {
            let item = item?;
            if classes && !item.path().extension().is_some_and(|e| e == "class") {
                continue;
            }
            let name = item.file_name().into_string().map_err(|_| io::Error::other("Invalid input name."))?;
            leaf(&name)?;
            let mut src = open_regular(&item.path())?;
            if reserved(&name) || !names.insert(name.clone()) {
                return Err(io::Error::other(format!("{name} is reserved by the runner.")));
            }
            if let Some(work) = work {
                let mut dest = File::create_new(work.join(name))?;
                io::copy(&mut src, &mut dest)?;
            }
        }
    }
    if !names.contains(class) || !names.contains(script) {
        return Err(io::Error::other(format!("Check the saved {script} and {class}.")));
    }
    Ok(names)
}

pub(super) fn entries(dir: &Path) -> io::Result<Vec<(String, bool)>> {
    check_folder(dir)?;
    let mut entries = vec![];
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name().into_string().map_err(|_| io::Error::other("A file name is not Unicode."))?;
        leaf(&name)?;
        let meta = item.metadata()?;
        if linked(&meta) || !(meta.is_file() || meta.is_dir()) {
            return Err(io::Error::other(format!("Cannot collect the link or special file {name}.")));
        }
        entries.push((name, meta.is_dir()));
    }
    entries.sort();
    Ok(entries)
}
