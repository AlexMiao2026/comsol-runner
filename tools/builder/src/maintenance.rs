use crate::{project, ID};
use builder_core::{
    confirm_cleanup, execute_cleanup, load_cleanup_manifest, plan_cleanup, print_cleanup_plan, print_standard_info,
    verify_cleanup_plan_authorization, BuildError, BuildResult, CleanLevel, CleanTargetSelection, CleanupManifest,
    Host, InfoLine, Runtime,
};

fn manifest(rt: &Runtime) -> BuildResult<CleanupManifest> {
    let manifest = load_cleanup_manifest(rt.root())?;
    if manifest.project() != ID {
        return Err(BuildError::new("Wrong COMSOL runner cleanup manifest"));
    }
    Ok(manifest)
}

pub(crate) fn clean(rt: &Runtime, level: CleanLevel) -> BuildResult<()> {
    let plan = plan_cleanup(rt, &manifest(rt)?, level, CleanTargetSelection::Project)?;
    print_cleanup_plan(&plan);
    verify_cleanup_plan_authorization(&plan)?;
    if plan.has_ready_targets() {
        let targets: Vec<_> =
            plan.targets.iter().filter(|target| target.present).map(|target| target.path.clone()).collect();
        let preflight = || {
            rt.require_disk_images_unmounted(&targets)?;
            project::require_idle(rt, &targets)
        };
        preflight()?;
        if !confirm_cleanup(rt, &plan)? {
            println!("Cleanup cancelled.");
            return Ok(());
        }
        preflight()?;
    }
    execute_cleanup(rt, &plan)?.require_success()?;
    rt.mark_cleanup_succeeded()
}

pub(crate) fn test(rt: &Runtime, full: bool) -> BuildResult<()> {
    // Host regression relinks debug programs, so check for active users before running it.
    let mut args = vec!["-B", "tools/builder/test.py", "run"];
    if full {
        project::prepare_inputs(rt, false)?;
        args.push("--full");
    }
    let env = [
        ("CARGO_TARGET_DIR".into(), Some(project::claim_target_root(rt)?.display().to_string())),
        ("PYTHONUTF8".into(), Some("1".into())),
    ];
    match rt.host() {
        Host::Windows => {
            args.insert(0, "-3");
            rt.run("py", args, rt.root(), &env)
        }
        Host::Macos => rt.run("python3", args, rt.root(), &env),
    }
}

pub(crate) fn info(rt: &Runtime) -> BuildResult<()> {
    let mut extra = vec![
        InfoLine { suffix: "build installer dist|max|release", detail: "package one tier without opening the output" },
        InfoLine { suffix: "test [full]", detail: "run changed checks or explicitly select host regression with builds" },
        InfoLine { suffix: "kill | unlock", detail: "close managed windows only, leaving the engine and jobs running" },
        InfoLine {
            suffix: "clean [build|deep|purge]",
            detail: "only purge removes published Builder apps and installers",
        },
    ];
    if rt.host() == Host::Macos {
        extra.push(InfoLine {
            suffix: "app-self [dist|max|release]",
            detail: "install in /Applications and open (default Max)",
        });
    }
    print_standard_info(rt, "COMSOL runner", &extra);
    println!("  Builder outputs  {}", project::output_root(rt)?.display());
    Ok(())
}

pub(crate) fn doctor(rt: &Runtime) -> BuildResult<()> {
    rt.doctor_header("COMSOL runner");
    manifest(rt)?;
    let mut files =
        vec!["Cargo.toml", "Cargo.lock", "backend/cli/Cargo.toml", "backend/engine/Cargo.toml", "tools/builder/test.py"];
    let mut tools = vec!["cargo", "rustc", "git"];
    match rt.host() {
        Host::Windows => {
            files.extend([
                "frontend/windows/package.json",
                "frontend/windows/package-lock.json",
                "frontend/windows/src-tauri/Cargo.toml",
                "frontend/windows/src-tauri/tauri.conf.json",
                "tools/builder/package/windows.json",
            ]);
            tools.extend(["py", "node", "npm", "powershell.exe"]);
        }
        Host::Macos => {
            files.extend([
                "frontend/mac/build.sh",
                "frontend/mac/Package.swift",
                "frontend/mac/App/Info.plist",
                "frontend/mac/bridge/Cargo.toml",
            ]);
            tools.extend([
                "python3",
                "zsh",
                "swift",
                "xcodebuild",
                "plutil",
                "codesign",
                "install",
                "ditto",
                "hdiutil",
                "ln",
                "open",
            ]);
        }
    }
    for file in files {
        rt.assert_file(file, "project file")?;
    }
    for tool in tools {
        if rt.dry_run() {
            rt.print_dry_run(&format!("check for {tool}"));
        } else {
            println!("  [ok] {tool}  {}", rt.require_program(tool)?.display());
        }
    }
    if rt.host() == Host::Macos {
        rt.run("zsh", ["-n", "frontend/mac/build.sh"], rt.root(), &[])?;
        rt.run("xcodebuild", ["-version"], rt.root(), &[])?;
    }
    Ok(())
}
