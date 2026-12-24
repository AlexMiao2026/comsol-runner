use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use builder_core::{BuildError, BuildResult, BuildTier, Host, Runtime};

use crate::project::{self, APP, BUNDLE_ID, INSTALL};
use crate::ID;

const WINDOWS: &str = "frontend/windows";
const WINDOW: &str = "comsol-runner.exe";

pub(crate) fn dev(rt: &Runtime) -> BuildResult<()> {
    let built = compile(rt, None)?;
    let app = match rt.host() {
        Host::Windows => built,
        Host::Macos => publish_mac(rt, &built, &Path::new("dev").join(APP), false)?,
    };
    project::launch(rt, &app)
}

pub(crate) fn tier(rt: &Runtime, tier: BuildTier) -> BuildResult<()> {
    let built = compile(rt, Some(tier))?;
    let relative = project::tier_path(rt.host(), tier);
    match rt.host() {
        Host::Windows => {
            let app = project::output_root(rt)?.join(relative);
            let source = built.parent().expect("Cargo output");
            let destination = app.parent().expect("tier folder");
            project::replace(rt, &app, true, || {
                rt.create_directory(destination)?;
                for program in ["comsolq.exe", "comsolq-engine.exe"] {
                    rt.copy_file(&source.join(program), &destination.join(program))?;
                }
                rt.copy_file(&built, &app)?;
                project::verify(rt, &app)?;
                Ok(app.clone())
            })?;
            rt.print_artifact(&app, "COMSOL runner")
        }
        Host::Macos => publish_mac(rt, &built, &relative, true).map(|_| ()),
    }
}

pub(crate) fn app_self(rt: &Runtime) -> BuildResult<()> {
    if rt.host() != Host::Macos {
        return Err(BuildError::new("app-self requires macOS"));
    }
    let built = compile(rt, Some(BuildTier::Max))?;
    let app = publish_mac(rt, &built, &Path::new("self-use").join(APP), false)?;
    let installed = project::replace(rt, Path::new(INSTALL), false, || rt.install_macos_app(&app, &[BUNDLE_ID]))?;
    project::launch(rt, &installed)
}

fn environment(root: &Path, host: Host, tier: Option<BuildTier>) -> Vec<(String, Option<String>)> {
    let mut env = tier.map(|t| t.release_environment(host)).unwrap_or_default();
    env.push(("CARGO_TARGET_DIR".into(), Some(root.join("target").display().to_string())));
    if host == Host::Macos {
        // build.sh runs the debug binding generator even for a release app.
        env.push(("CARGO_PROFILE_DEV_STRIP".into(), Some("none".into())));
        env.push(("MACOSX_DEPLOYMENT_TARGET".into(), Some("15.0".into())));
    }
    env
}

fn cargo_args(host: Host, release: bool) -> Vec<&'static str> {
    let mut args = vec!["build", "--locked"];
    if release {
        args.push("--release");
    }
    args.extend(["-p", "comsolq", "-p", "comsolq-engine"]);
    if host == Host::Windows {
        // Embed the pages for run dev too, so reopening it does not need Vite.
        args.extend(["-p", "comsol-runner-windows", "--features", "comsol-runner-windows/custom-protocol"]);
    }
    args
}

fn compile(rt: &Runtime, tier: Option<BuildTier>) -> BuildResult<PathBuf> {
    let release = tier.is_some();
    let profile = if release { "release" } else { "debug" };
    let target = rt.path("target").join(profile);
    let env = environment(rt.root(), rt.host(), tier);
    project::prepare_build(rt, release)?;
    if rt.host() == Host::Windows {
        rt.run("npm", ["run", "vite:build"], &rt.path(WINDOWS), &[])?;
    }
    rt.run("cargo", cargo_args(rt.host(), release), rt.root(), &env)?;
    let app = match rt.host() {
        Host::Windows => target.join(WINDOW),
        Host::Macos => {
            rt.run("zsh", ["frontend/mac/build.sh", profile], rt.root(), &env)?;
            stage_mac(rt, &target.join("comsolq"))?
        }
    };
    project::verify(rt, &app)?;
    Ok(app)
}

fn stage_mac(rt: &Runtime, cli: &Path) -> BuildResult<PathBuf> {
    // Keep the standalone build unchanged. It already contains the signed engine.
    project::require_idle(rt, &[rt.project_build_cache_root(ID)?.join("stage")])?;
    let stage = rt.fresh_build_cache_directory(ID, "stage")?;
    let app = stage.join(APP);
    let source = rt.path("frontend/mac/.generated").join(APP);
    rt.run("ditto", [source.as_os_str(), app.as_os_str()], rt.root(), &[])?;
    let command = app.join("Contents/MacOS/comsolq");
    rt.run("install", [OsStr::new("-m"), OsStr::new("755"), cli.as_os_str(), command.as_os_str()], rt.root(), &[])?;
    for path in [&command, &app] {
        rt.run("codesign", ["--force", "--sign", "-", &path.display().to_string()], rt.root(), &[])?;
    }
    Ok(app)
}

fn publish_mac(rt: &Runtime, source: &Path, relative: &Path, reopen: bool) -> BuildResult<PathBuf> {
    let destination = rt.artifact_path(ID, relative)?;
    let app = project::replace(rt, &destination, reopen, || rt.publish_artifact_directory(ID, source, relative))?;
    println!("  App bundle  {}", app.display());
    Ok(app)
}

pub(crate) fn installer(rt: &Runtime) -> BuildResult<()> {
    let built = compile(rt, Some(BuildTier::Release))?;
    let installer = match rt.host() {
        Host::Windows => windows_installer(rt)?,
        Host::Macos => disk_image(rt, built.parent().expect("staged app"))?,
    };
    rt.print_artifact(&installer, "COMSOL runner installer")?;
    rt.reveal(&installer)
}

fn windows_installer(rt: &Runtime) -> BuildResult<PathBuf> {
    let bundle = rt.path("target/release/bundle/nsis");
    let installers = project::output_root(rt)?.join("installers");
    project::require_idle(rt, std::slice::from_ref(&bundle))?;
    // Tauri resolves the resource map from src-tauri. Bundle the exact Cargo outputs above.
    let started = SystemTime::now();
    rt.run(
        "node",
        [
            "../node_modules/@tauri-apps/cli/tauri.js",
            "bundle",
            "--ci",
            "--no-binary-patching",
            "--features",
            "custom-protocol",
            "--bundles",
            "nsis",
            "--config",
            "../../../tools/builder/package/windows.json",
        ],
        &rt.path(WINDOWS).join("src-tauri"),
        &environment(rt.root(), Host::Windows, Some(BuildTier::Release)),
    )?;
    let setup = rt.newest_entry(&bundle, "-setup.exe")?;
    if !rt.dry_run() {
        verify_setup(&setup, started)?;
    }
    let destination = installers.join(setup.file_name().expect("NSIS filename"));
    project::require_idle(rt, std::slice::from_ref(&destination))?;
    rt.wait_unlocked(&destination)?;
    rt.create_directory(&installers)?;
    rt.copy_file(&setup, &destination)?;
    Ok(destination)
}

fn verify_setup(setup: &Path, started: SystemTime) -> BuildResult<()> {
    let metadata = setup.symlink_metadata().map_err(|e| BuildError::new(format!("{}: {e}", setup.display())))?;
    if !metadata.is_file() || metadata.len() == 0 || !metadata.modified().is_ok_and(|time| time >= started) {
        return Err(BuildError::new(format!("NSIS did not create a new installer at {}", setup.display())));
    }
    Ok(())
}

fn disk_image(rt: &Runtime, stage: &Path) -> BuildResult<PathBuf> {
    let roots = [rt.project_build_cache_root(ID)?.join("images"), rt.artifact_path(ID, "installer/macos")?];
    rt.require_disk_images_unmounted(&roots)?;
    let name = format!("COMSOL runner-{}.dmg", std::env::consts::ARCH);
    let image = rt.fresh_build_cache_directory(ID, "images")?.join(&name);
    rt.run("ln", ["-s", "/Applications", "Applications"], stage, &[])?;
    rt.run(
        "hdiutil",
        [
            OsStr::new("create"),
            OsStr::new("-volname"),
            OsStr::new("COMSOL runner"),
            OsStr::new("-srcfolder"),
            stage.as_os_str(),
            OsStr::new("-format"),
            OsStr::new("UDZO"),
            image.as_os_str(),
        ],
        rt.root(),
        &[],
    )?;
    rt.run("hdiutil", [OsStr::new("verify"), image.as_os_str()], rt.root(), &[])?;
    rt.require_disk_images_unmounted(&roots)?;
    rt.publish_artifact_file(ID, &image, Path::new("installer/macos").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_from_a_previous_build_is_never_published() {
        let file = std::env::current_exe().unwrap();
        let modified = file.metadata().unwrap().modified().unwrap();
        verify_setup(&file, modified).unwrap();
        assert!(verify_setup(&file, modified + std::time::Duration::from_secs(1)).is_err());
        assert!(verify_setup(file.parent().unwrap(), SystemTime::UNIX_EPOCH).is_err());
    }

    #[test]
    fn debug_and_release_have_the_same_sibling_programs() {
        for release in [false, true] {
            let mac = cargo_args(Host::Macos, release);
            assert_eq!(mac.contains(&"--release"), release);
            assert!(mac.contains(&"--locked"));
            assert!(mac.ends_with(&["-p", "comsolq", "-p", "comsolq-engine"]));
            let win = cargo_args(Host::Windows, release);
            assert!(win.starts_with(&mac));
            assert!(win.ends_with(&["--features", "comsol-runner-windows/custom-protocol"]));
        }
    }

    #[test]
    fn tier_settings_also_reach_swift_binding_generation() {
        let root = Path::new("project with spaces");
        for host in [Host::Macos, Host::Windows] {
            for tier in [None, Some(BuildTier::Dist), Some(BuildTier::Max), Some(BuildTier::Release)] {
                let env = environment(root, host, tier);
                let value = |key: &str| env.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.as_deref());
                assert_eq!(value("CARGO_TARGET_DIR").map(Path::new), Some(root.join("target").as_path()));
                assert_eq!(value("CARGO_PROFILE_DEV_STRIP"), (host == Host::Macos).then_some("none"));
                assert_eq!(value("RUSTFLAGS"), tier.and_then(|t| t.rustflags(host)));
            }
        }
    }
}
