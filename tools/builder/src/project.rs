use crate::ID;
use builder_core::{normalize_process_path, BuildError, BuildResult, BuildTier, Host, ProcessInfo, Runtime};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(crate) const APP: &str = "COMSOL runner.app";
pub(crate) const BUNDLE_ID: &str = "io.github.alexmiao2026.comsol-runner";
const DEBUG: &str = "target/debug/comsol-runner.exe";
/// Cargo's default for the workspace. Builder can place it on another volume on a Mac.
const WORKSPACE_TARGET: &str = "target";
const TIERS: [BuildTier; 3] = [BuildTier::Dist, BuildTier::Max, BuildTier::Release];

pub(crate) fn tier_path(host: Host, tier: BuildTier) -> PathBuf {
    let suffix = match host {
        Host::Windows => "exe",
        Host::Macos => "app",
    };
    Path::new("tiers").join(tier.key()).join(format!("COMSOL runner-{}.{suffix}", tier.output_label()))
}

pub(crate) fn target_root(rt: &Runtime) -> BuildResult<PathBuf> {
    rt.cargo_target_directory(ID, WORKSPACE_TARGET)
}

/// Same folder, recorded as this checkout's before Cargo writes.
pub(crate) fn claim_target_root(rt: &Runtime) -> BuildResult<PathBuf> {
    rt.claim_cargo_target_directory(ID, WORKSPACE_TARGET)
}

pub(crate) fn output_root(rt: &Runtime) -> BuildResult<PathBuf> {
    match rt.host() {
        Host::Windows => Ok(rt.path("tools/builder/out")),
        Host::Macos => rt.project_artifact_root(ID),
    }
}

fn window(host: Host, app: &Path) -> PathBuf {
    match host {
        Host::Windows => app.to_owned(),
        Host::Macos => app.join("Contents/MacOS/COMSOLRunner"),
    }
}

pub(crate) fn verify(rt: &Runtime, app: &Path) -> BuildResult<()> {
    let ui = window(rt.host(), app);
    let dir = ui.parent().ok_or_else(|| BuildError::new("Missing app directory"))?;
    let suffix = rt.host().exe_suffix();
    let cli = dir.join(format!("comsolq{suffix}"));
    let engine = dir.join(format!("comsolq-engine{suffix}"));
    for path in [&ui, &cli, &engine] {
        if !rt.dry_run() && !path.is_file() {
            return Err(BuildError::new(format!("Missing executable: {}", path.display())));
        }
        if rt.host() == Host::Macos {
            rt.run("test", [OsStr::new("-x"), path.as_os_str()], rt.root(), &[])?;
        }
    }
    if rt.host() == Host::Macos {
        verify_id(rt, app)?;
        rt.run("codesign", ["--verify", "--deep", "--strict", &app.display().to_string()], rt.root(), &[])?;
    }
    Ok(())
}

fn verify_id(rt: &Runtime, app: &Path) -> BuildResult<()> {
    let plist = app.join("Contents/Info.plist");
    let id =
        rt.capture("plutil", ["-extract", "CFBundleIdentifier", "raw", &plist.display().to_string()], rt.root(), &[])?;
    if !rt.dry_run() && id.trim() != BUNDLE_ID {
        return Err(BuildError::new(format!("Unexpected bundle identifier at {}", app.display())));
    }
    Ok(())
}

fn normalized(host: Host, path: &Path) -> PathBuf {
    PathBuf::from(normalize_process_path(&path.to_string_lossy(), host))
}

fn check_processes(
    host: Host,
    processes: &[ProcessInfo],
    roots: &[PathBuf],
    allowed_window: Option<&Path>,
) -> BuildResult<()> {
    let roots: Vec<_> = roots.iter().map(|root| normalized(host, root)).collect();
    let allowed_window = allowed_window.map(|path| normalized(host, path));
    for process in processes {
        let path = normalized(host, Path::new(&process.executable));
        if Some(&path) != allowed_window.as_ref() && roots.iter().any(|root| path.starts_with(root)) {
            return Err(BuildError::new(format!(
                "{} is running (PID {}). Wait for it to finish before retrying.",
                process.executable, process.pid
            )));
        }
    }
    Ok(())
}

pub(crate) fn require_idle(rt: &Runtime, roots: &[PathBuf]) -> BuildResult<()> {
    if rt.dry_run() {
        rt.print_dry_run("refuse changes to running programs, including the engine and CLI");
    }
    check_processes(rt.host(), &rt.processes()?, roots, None)
}

// Builder's Windows tree kill would also end an engine started from the window.
// Hold the process handle while checking the original path and creation time.
fn close_windows_process(rt: &Runtime, process: &ProcessInfo) -> BuildResult<()> {
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$window = Get-Process -Id $env:RUNNER_WINDOW_PID -ErrorAction SilentlyContinue
if (!$window) { exit 0 }
$null = $window.Handle
$original = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $window.Id)
if ($window.HasExited) { exit 0 }
if ($window.Path -ne $env:RUNNER_WINDOW_PATH -or
    $original.CreationDate.ToUniversalTime().ToString('o') -ne $env:RUNNER_WINDOW_START) {
    throw 'Runner window identity changed. Nothing was stopped.'
}
$window.Kill()
if (!$window.WaitForExit(5000)) { throw 'Runner window is still open.' }
"#;
    rt.run(
        "powershell.exe",
        ["-NoProfile", "-NonInteractive", "-Command", SCRIPT],
        rt.root(),
        &[
            ("RUNNER_WINDOW_PID".into(), Some(process.pid.to_string())),
            ("RUNNER_WINDOW_PATH".into(), Some(process.executable.clone())),
            ("RUNNER_WINDOW_START".into(), Some(process.start_identity.clone())),
        ],
    )
}

fn selected_windows(host: Host, windows: &[PathBuf], processes: Vec<ProcessInfo>) -> Vec<ProcessInfo> {
    let paths: Vec<_> = windows.iter().map(|path| normalized(host, path)).collect();
    processes.into_iter().filter(|p| paths.contains(&normalized(host, Path::new(&p.executable)))).collect()
}

fn close(rt: &Runtime, windows: &[PathBuf], processes: Vec<ProcessInfo>) -> BuildResult<bool> {
    if rt.dry_run() {
        rt.print_dry_run("close only the selected runner windows, leaving the engine and jobs alone");
        return Ok(false);
    }
    let running = selected_windows(rt.host(), windows, processes);
    match rt.host() {
        Host::Macos => {
            rt.kill_processes(&running, "COMSOL runner windows")?;
        }
        Host::Windows => {
            for process in &running {
                close_windows_process(rt, process)?;
            }
            for path in windows {
                rt.wait_unlocked(path)?;
            }
        }
    }
    Ok(!running.is_empty())
}

pub(crate) fn stop(rt: &Runtime) -> BuildResult<()> {
    let root = output_root(rt)?;
    let mut windows = TIERS.map(|tier| window(rt.host(), &root.join(tier_path(rt.host(), tier)))).to_vec();
    match rt.host() {
        Host::Windows => windows.push(rt.path(DEBUG)),
        Host::Macos => {
            for dir in ["dev", "self-use"] {
                windows.push(window(rt.host(), &root.join(dir).join(APP)));
            }
        }
    }
    close(rt, &windows, rt.processes()?)?;
    Ok(())
}

pub(crate) fn prepare_build(rt: &Runtime, release: bool) -> BuildResult<()> {
    if !release && rt.host() == Host::Windows {
        let debug = rt.path(DEBUG);
        let processes = rt.processes()?;
        check_processes(rt.host(), &processes, &[rt.path("target/debug")], Some(&debug))?;
        close(rt, &[debug], processes)?;
    }
    prepare_inputs(rt, release)
}

pub(crate) fn prepare_inputs(rt: &Runtime, release: bool) -> BuildResult<()> {
    let profile = if release { "release" } else { "debug" };
    let mut roots = vec![target_root(rt)?.join(profile)];
    if rt.host() == Host::Macos {
        roots.push(rt.path("frontend/mac/.generated"));
        roots.push(rt.path("frontend/mac/.build"));
    }
    require_idle(rt, &roots)?;
    if rt.host() == Host::Windows {
        rt.ensure_node_modules(&rt.path("frontend/windows"))?;
    }
    Ok(())
}

pub(crate) fn run_tier(rt: &Runtime, tier: &str) -> BuildResult<()> {
    let app = if rt.host() == Host::Windows && tier == "dev" {
        rt.path(DEBUG)
    } else {
        output_root(rt)?.join(tier_path(rt.host(), BuildTier::parse(tier)?))
    };
    launch(rt, &app)
}

pub(crate) fn launch(rt: &Runtime, app: &Path) -> BuildResult<()> {
    verify(rt, app)?;
    stop(rt)?;
    open(rt, app)
}

fn open(rt: &Runtime, app: &Path) -> BuildResult<()> {
    match rt.host() {
        Host::Windows => rt.launch(app),
        Host::Macos => rt.launch_macos_app(app),
    }
}

pub(crate) fn replace(
    rt: &Runtime,
    app: &Path,
    reopen: bool,
    swap: impl FnOnce() -> BuildResult<PathBuf>,
) -> BuildResult<PathBuf> {
    let root = match rt.host() {
        Host::Windows => app.parent().ok_or_else(|| BuildError::new("Missing tier directory"))?,
        Host::Macos => {
            if !rt.dry_run() && app.exists() {
                verify_id(rt, app)?;
            }
            app
        }
    };
    let roots = [root.to_owned()];
    let ui = window(rt.host(), app);
    let processes = rt.processes()?;
    check_processes(rt.host(), &processes, &roots, Some(&ui))?;
    let was_open = close(rt, std::slice::from_ref(&ui), processes)?;
    let result = require_idle(rt, &roots).and_then(|_| swap());
    match result {
        Ok(output) => {
            if was_open && reopen {
                verify(rt, &output)?;
                open(rt, &output)?;
            }
            Ok(output)
        }
        Err(error) => {
            if was_open && ui.is_file() {
                open(rt, app)?;
            }
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(path: &Path) -> ProcessInfo {
        ProcessInfo {
            pid: 31,
            parent_pid: None,
            start_identity: String::new(),
            name: String::new(),
            executable: path.display().to_string(),
            command_line: String::new(),
        }
    }

    #[test]
    fn closing_windows_excludes_children_and_other_checkouts() {
        for host in [Host::Windows, Host::Macos] {
            let app = tier_path(host, BuildTier::Max);
            let ui = window(host, &app);
            let mut engine = running(&ui.with_file_name(format!("comsolq-engine{}", host.exe_suffix())));
            engine.parent_pid = Some(31);
            engine.pid = 32;
            let mut other = running(&Path::new("another copy").join(&ui));
            other.command_line = ui.display().to_string();
            let processes = vec![running(&ui), engine, other, running(&ui.with_extension("bak"))];
            assert_eq!(selected_windows(host, std::slice::from_ref(&ui), processes), [running(&ui)]);
        }
    }

    #[test]
    fn only_the_selected_window_can_be_replaced_while_running() {
        for host in [Host::Windows, Host::Macos] {
            let root = Path::new("checkout with spaces");
            let app = root.join(tier_path(host, BuildTier::Max));
            let ui = window(host, &app);
            let dir = ui.parent().unwrap();
            let roots = [root.join("tiers/max")];
            let check = |path: &Path| check_processes(host, &[running(path)], &roots, Some(&ui));
            check(&ui).unwrap();
            check(&root.join("tiers/max-other/comsolq")).unwrap();
            check(&root.join(tier_path(host, BuildTier::Dist))).unwrap();
            for name in ["comsolq-engine", "comsolq", "COMSOLRunner-copy"] {
                assert!(check(&dir.join(format!("{name}{}", host.exe_suffix()))).is_err());
            }
            assert!(check_processes(host, &[running(&ui)], &roots, None).is_err());
        }
    }

    #[test]
    fn windows_cleanup_matches_canonical_paths_and_preserves_directory_boundaries() {
        let roots = [PathBuf::from(r"\\?\D:\Project Root\target")];
        let check = |path: &str| check_processes(Host::Windows, &[running(Path::new(path))], &roots, None);
        assert!(check("d:/PROJECT ROOT/target/debug/comsolq-engine.exe").is_err());
        check("d:/PROJECT ROOT/target-old/debug/comsolq-engine.exe").unwrap();
    }
}
