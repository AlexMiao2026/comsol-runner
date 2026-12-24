//! Never open an address or a folder on the wrong computer.

use crate::shared::Result;
use comsolq_engine::runs::worker::check_folder;
use std::path::{Component, Path};

pub(super) fn remote(system: &str, text: &str) -> Result<()> {
    let windows = system.starts_with("Windows");
    let bytes = text.as_bytes();
    let absolute = if windows {
        bytes.len() > 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
            && !text[2..].contains(':')
    } else {
        text.starts_with('/') && !text.starts_with("//") && text.len() > 1
    };
    if !absolute || text.chars().any(char::is_control) || text.split(['/', '\\']).any(|s| matches!(s, "." | "..")) {
        return Err("Give the full folder path on the other computer.".into());
    }
    Ok(())
}

// A new job folder can be created by the first submission. A preview never creates it.
fn storage(folder: &Path) -> Result<()> {
    if !folder.is_absolute()
        || folder.file_name().is_none()
        || folder.components().any(|part| matches!(part, Component::ParentDir))
    {
        return Err("Give a full path for a dedicated job folder.".into());
    }
    match check_folder(folder) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            check_folder(folder.parent().ok_or("Missing parent folder.")?)?;
        }
        other => other?,
    }
    Ok(())
}

pub fn isolated_folder(home: &Path, saved: &Path) -> bool {
    saved != home && saved.starts_with(home) && storage(saved).is_ok()
}

pub(super) fn jobs(folder: &Path, project: &Path) -> Result<()> {
    if let Some(home) = std::env::var_os("COMSOLQ_HOME") {
        #[cfg(unix)]
        let home = Path::new(&home).canonicalize()?;
        #[cfg(windows)]
        let home = std::path::absolute(home)?;
        if !isolated_folder(&home, folder) {
            return Err("Choose a job folder inside COMSOLQ_HOME.".into());
        }
    } else {
        storage(folder)?;
    }
    let canonical = folder.canonicalize().or_else(|_| -> Result<_> {
        Ok(folder
            .parent()
            .ok_or("Missing parent folder.")?
            .canonicalize()?
            .join(folder.file_name().ok_or("Missing folder name.")?))
    })?;
    if project.is_absolute() && canonical.starts_with(project) {
        return Err("Choose a job folder outside the project.".into());
    }
    Ok(())
}

pub(super) fn installation(folder: &Path) -> Result<String> {
    check_folder(folder)?;
    let programs: &[&str] =
        if cfg!(windows) { &["bin/win64/comsolbatch.exe", "bin/win64/comsolcompile.exe"] } else { &["bin/comsol"] };
    for program in programs {
        if !folder.join(program).is_file() {
            return Err(format!("Choose the Multiphysics folder containing {program}.").into());
        }
    }
    // A custom installation may have no release number in its path.
    let release = folder.ancestors().find_map(|path| {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        let number: u32 = name.strip_prefix("comsol")?.parse().ok()?;
        Some(format!("{}.{}", number / 10, number % 10))
    });
    Ok(release.unwrap_or_else(|| "version unknown".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn directories_are_checked_without_creation_or_execution() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().canonicalize()?;
        let new = home.join("jobs");
        assert!(isolated_folder(&home, &new));
        assert!(!new.exists());
        assert!(!isolated_folder(&home, &home.join("../jobs")));
        assert!(!isolated_folder(&home, &home));
        assert!(!isolated_folder(&home, home.parent().unwrap()));
        let app = home.join("COMSOL64/Multiphysics");
        fs::create_dir_all(app.join("bin/win64"))?;
        assert!(installation(&app).is_err());
        for program in ["bin/comsol", "bin/win64/comsolbatch.exe", "bin/win64/comsolcompile.exe"] {
            fs::write(app.join(program), "")?;
        }
        assert_eq!(installation(&app)?, "6.4");
        assert!(remote("Windows 11", r"D:\jobs").is_ok());
        assert!(remote("macOS 27", "/jobs").is_ok());
        assert!(remote("Windows 11", r"\\server\jobs").is_err());
        assert!(remote("macOS 27", "/jobs/../home").is_err());
        Ok(())
    }
}
