//! One command line for both process adapters. Model files always go through RunModel.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs, io};

pub const RUN_MODEL: &str = include_str!("RunModel.java");
pub const SCRIPT_LOG: &str = "script.log";
pub const BATCH_LOG: &str = "batch.log";
pub const STATUS: &str = "out.mph.status";
pub const SAVED_MODEL: &str = "out_Model.mph";

#[derive(Clone, Debug)]
pub struct Invocation {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub folder: PathBuf,
}

impl Invocation {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args).current_dir(&self.folder).stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }
}

#[derive(Clone, Debug)]
pub struct Comsol {
    installation: PathBuf,
    replay: Option<Replay>,
}

#[derive(Clone, Debug)]
struct Replay {
    program: PathBuf,
    home: PathBuf,
}

impl Replay {
    fn environment() -> io::Result<Option<Self>> {
        env::var_os("COMSOLQ_REPLAY")
            .map(|program| Self::new(program.into(), env::var_os("COMSOLQ_HOME").map(PathBuf::from)))
            .transpose()
    }

    fn new(program: PathBuf, home: Option<PathBuf>) -> io::Result<Self> {
        if !program.is_absolute() || !program.is_file() {
            return Err(io::Error::other("COMSOLQ_REPLAY must be the full path of the replay program."));
        }
        let invalid = || io::Error::other("Replay needs a separate COMSOLQ_HOME inside the temporary folder.");
        let home = home.filter(|p| p.is_absolute() && p.is_dir()).ok_or_else(invalid)?.canonicalize()?;
        let temp = env::temp_dir().canonicalize()?;
        if home == temp || !home.starts_with(temp) {
            return Err(invalid());
        }
        Ok(Self { program, home })
    }
}

impl Comsol {
    /// The installation is the Multiphysics folder. A bad replay setting must never start a real solve.
    pub fn new(installation: &Path) -> io::Result<Self> {
        let replay = Replay::environment()?;
        if replay.is_none() && !installation.is_absolute() {
            return Err(io::Error::other("Set the full path of the COMSOL installation."));
        }
        Ok(Self { installation: installation.into(), replay })
    }

    pub fn is_replay(&self) -> bool {
        self.replay.is_some()
    }

    /// Compile helpers first in the same folder as the script.
    pub fn compile(&self, folder: &Path, source: &str) -> io::Result<Invocation> {
        check_name(source, "java")?;
        let mut call = self.prepare(folder, "compile", None, false)?;
        call.args.push(folder.join(source).into());
        Ok(call)
    }

    /// Run the compiled script with one argument per parameter. Leave saving on, even on failure.
    pub fn batch(
        &self,
        folder: &Path,
        class: &str,
        cores: u32,
        java_io: bool,
        args: &[String],
    ) -> io::Result<Invocation> {
        let inspect = class == "RunModel.class" && args.get(1).is_some_and(|s| s == "look");
        let mut call = self.batch_mode(folder, class, cores, java_io, args, !inspect)?;
        if cfg!(target_os = "macos") && !inspect && !self.is_replay() {
            // Image exports can stall over SSH with the default renderer. COMSOL takes renderer options before "batch".
            call.args.splice(0..0, ["-3drend".into(), "sw".into()]);
        }
        Ok(call)
    }

    pub(super) fn batch_mode(
        &self,
        folder: &Path,
        class: &str,
        cores: u32,
        java_io: bool,
        args: &[String],
        save: bool,
    ) -> io::Result<Invocation> {
        check_name(class, "class")?;
        if cores == 0 || args.iter().any(|arg| arg.starts_with('-') || arg.contains(['\0', '\r', '\n'])) {
            return Err(io::Error::other("Check the number of cores and the arguments of the script."));
        }
        if class == "RunModel.class" {
            check_name(args.first().map_or("", String::as_str), "mph")?;
            if args.get(1).is_none_or(|tag| tag.trim().is_empty()) {
                return Err(io::Error::other("RunModel needs the name of the study."));
            }
        }
        let mut call = self.prepare(folder, "batch", Some(cores), java_io)?;
        call.args.extend(["-batchlog".into(), folder.join(BATCH_LOG).into()]);
        if save {
            call.args.extend(["-outputfile".into(), folder.join("out.mph").into()]);
        } else {
            call.args.push("-nosave".into());
        }
        call.args.extend(["-inputfile".into(), folder.join(class).into()]);
        call.args.extend(args.iter().map(OsString::from));
        Ok(call)
    }

    pub fn inspect(&self, folder: &Path, model: &str) -> io::Result<Invocation> {
        self.batch(folder, "RunModel.class", 2, false, &[model.into(), "look".into()])
    }

    fn prepare(&self, folder: &Path, target: &str, cores: Option<u32>, java_io: bool) -> io::Result<Invocation> {
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(io::Error::other("Use the full path of the working folder."));
        }
        let mut args: Vec<OsString> = Vec::new();
        let program = if let Some(replay) = &self.replay {
            if !folder.canonicalize()?.starts_with(&replay.home) {
                return Err(io::Error::other("The replay folder must be inside COMSOLQ_HOME."));
            }
            args.push(format!("--{target}").into());
            replay.program.clone()
        } else if cfg!(windows) {
            self.installation.join("bin/win64").join(format!("comsol{target}.exe"))
        } else {
            self.installation.join("bin/comsol")
        };

        // COMSOL clears -data on startup. Give each call a fresh private folder, including helper compiles.
        let scratch = tempfile::Builder::new().prefix(target).tempdir_in(folder)?.keep();
        args.extend(["-migrateprefs".into(), "off".into()]);
        for (option, name) in [
            ("-prefsdir", "prefs"),
            ("-configuration", "configuration"),
            ("-data", "data"),
            ("-tmpdir", "tmp"),
            ("-recoverydir", "recovery"),
        ] {
            args.extend([option.into(), scratch.join(name).into()]);
        }
        if let Some(cores) = cores {
            args.extend(["-np".into(), cores.to_string().into()]);
        }
        if java_io {
            args.push("-Dcs.filepermission=full".into());
        }
        if !cfg!(windows) && self.replay.is_none() {
            args.push(target.into());
        }
        args.extend(["-classpathadd".into(), folder.into()]);
        Ok(Invocation { program, folder: folder.into(), args })
    }
}

/// Also checked by the example itself before it writes anything.
pub fn replay_home() -> io::Result<Option<PathBuf>> {
    Ok(Replay::environment()?.map(|replay| replay.home))
}

/// For tests that need the replay program: a missing or invalid setting fails before anything starts.
pub fn required_replay_home() -> io::Result<PathBuf> {
    replay_home()?.ok_or_else(|| io::Error::other("Set COMSOLQ_REPLAY and COMSOLQ_HOME to run replay tests."))
}

fn check_name(name: &str, extension: &str) -> io::Result<()> {
    if name.contains(['/', '\\', ':', '\0'])
        || !name.ends_with(&format!(".{extension}"))
        || name.len() <= extension.len() + 1
    {
        return Err(io::Error::other(format!("Expected the name of a .{extension} file without a folder.")));
    }
    Ok(())
}

/// Send COMSOL its documented stop request, even when the status file does not yet exist.
pub fn stop(folder: &Path) -> io::Result<()> {
    let status = folder.join(STATUS);
    match status.symlink_metadata() {
        Ok(entry) if !entry.is_file() => return Err(io::Error::other("The COMSOL status file is not a regular file.")),
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::write(status, "Stop 100\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_rendering_only_for_real_mac_solves() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut comsol = Comsol { installation: root.into(), replay: None };
        let solve = comsol.batch(root, "TipSweep.class", 2, false, &[])?;
        if cfg!(target_os = "macos") {
            assert!(solve.args.starts_with(&["-3drend".into(), "sw".into()]));
            assert!(solve.args.contains(&"batch".into()));
        } else {
            assert!(!solve.args.contains(&"-3drend".into()));
        }
        assert!(!comsol.compile(root, "TipSweep.java")?.args.contains(&"-3drend".into()));
        assert!(!comsol.inspect(root, "plate.mph")?.args.contains(&"-3drend".into()));
        comsol.replay = Some(Replay::new(env::current_exe()?, Some(root.into()))?);
        assert!(!comsol.batch(root, "TipSweep.class", 2, false, &[])?.args.contains(&"-3drend".into()));
        Ok(())
    }

    #[test]
    fn separate_arguments_and_folders() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let run = root.join("first run");
        fs::create_dir(&run)?;
        let comsol = Comsol { installation: root.into(), replay: None };
        let compile = comsol.compile(&run, "TipSweep.java")?;
        let args = ["gap=0.3 [mm]".to_string(), "gpu=off".to_string()];
        let batch = comsol.batch(&run, "TipSweep.class", 2, true, &args)?;
        let inspect = comsol.inspect(&run, "plate 2.mph")?;
        assert_eq!(compile.args.last(), Some(&OsString::from(run.join("TipSweep.java"))));
        assert!(batch.args.ends_with(&[
            "-inputfile".into(),
            run.join("TipSweep.class").into(),
            args[0].clone().into(),
            args[1].clone().into()
        ]));
        assert!(inspect.args.ends_with(&["plate 2.mph".into(), "look".into()]));
        assert!(inspect.args.contains(&"-nosave".into()));
        assert!(!batch.args.contains(&"-nosave".into()));
        assert!(batch.args.contains(&"-Dcs.filepermission=full".into()));
        assert!(!inspect.args.contains(&"-Dcs.filepermission=full".into()));
        for option in ["-prefsdir", "-configuration", "-data", "-tmpdir", "-recoverydir"] {
            let value =
                |call: &Invocation| PathBuf::from(&call.args[call.args.iter().position(|a| a == option).unwrap() + 1]);
            assert!(value(&batch).starts_with(&run));
            assert_ne!(value(&compile), value(&batch));
            assert_ne!(value(&inspect), value(&batch));
        }
        assert!(comsol.inspect(&run, "../wrong.mph").is_err());
        assert!(comsol.batch(&run, "TipSweep.class", 0, false, &[]).is_err());
        assert!(comsol.batch(&run, "TipSweep.class", 2, false, &["-nosave".into()]).is_err());
        stop(&run)?;
        assert_eq!(fs::read_to_string(run.join(STATUS))?, "Stop 100\n");
        Ok(())
    }

    #[test]
    fn replay_must_be_explicit_and_isolated() -> io::Result<()> {
        let exe = env::current_exe()?;
        let temp = tempfile::tempdir()?;
        let home = temp.path().to_path_buf();
        assert!(Replay::new(exe.clone(), None).is_err());
        assert!(Replay::new("replay".into(), Some(home.clone())).is_err());
        assert!(Replay::new(exe.clone(), Some(env::temp_dir())).is_err());
        let replay = Replay::new(exe, Some(home.clone()))?;
        let comsol = Comsol { installation: PathBuf::new(), replay: Some(replay) };
        assert_eq!(comsol.compile(&home, "RunModel.java")?.args[0], "--compile");
        assert_eq!(comsol.inspect(&home, "plate.mph")?.args[0], "--batch");
        assert!(comsol.compile(&env::temp_dir(), "RunModel.java").is_err());
        Ok(())
    }
}
