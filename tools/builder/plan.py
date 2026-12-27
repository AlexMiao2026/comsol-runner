"""Select the affected behavior and only the consumers that exercise its boundary."""

from pathlib import PurePosixPath

ENGINE = {
    "schedule": "lib", "memory": "lib", "relay": "lib", "runs": "lib",
    "bridge": "bin", "engine": "bin", "execution": "bin", "files": "bin", "gateway": "bin",
    "operations": "bin", "queue": "bin", "settings": "bin", "submission": "bin",
}

# Only test binaries with matching cases may have a filter.
CARGO = {
    **{name: ["comsolq-engine", *(["--lib"] if target == "lib" else ["--bin", "comsolq-engine"]),
              "--", name + "::"] for name, target in ENGINE.items()},
    "engine-shared": ["comsolq-engine", "--bin", "comsolq-engine", "--", "shared::"],
    "whole-way": ["comsolq-engine", "--test", "whole_way"],
    "cli": ["comsolq", "--bin", "comsolq"],
    "shared": ["comsolq-shared", "--lib"],
    "pages": ["comsolq-pages", "--lib"],
    "window": ["comsolq-pages", "--test", "window"],
    **{"page-" + page: ["comsolq-pages", "--lib", "--", page + "::"]
       for page in ("queue", "files", "settings")},
}
CHECKS = sorted([*CARGO, "adapter", "pages-apart", "colours", "example", "swift", "typescript",
                 "workflow", "history", "package", "scenarios", "rules", "regression"])


def route(path):
    parts = PurePosixPath(path).parts
    if path.endswith(".md"):
        return 0, ""
    if path in (".gitignore", ".gitattributes") or path.startswith("design/previews/"):
        return 0, ""
    if path in ("tools/builder/checks.py", "tools/builder/host.py", "tools/builder/lab.py",
                "tools/builder/test.py", "tools/check.py", "tools/check_scenarios.py", "tools/run_history.py",
                "tools/scratch.py", "tools/test_check_history.py"):
        return 1, "workflow history"
    if path in ("tools/builder/direct.py", "tools/builder/windows.mjs", "frontend/windows/package.json",
                "frontend/mac/build.sh", "tools/check_restart.ps1", "tools/check_jobs.py", "tools/check_bridge.py",
                "tools/desktop/measure.py", "tools/measure_engine.py", "backend/engine/database/check.py"):
        return 1, "workflow history"
    if path == "tools/check_local.py":
        return 1, "history scenarios"
    if path.startswith("tools/builder/") and path.endswith(".py"):
        return 1, "workflow"
    if path.startswith("tools/builder/") or path in ("builder.command", "builder.bat"):
        return 2, "workflow adapter"
    if path.startswith(("tools/scenarios/", "tools/test_scenarios")):
        return 1, "scenarios history"
    if path in ("tools/package_helper.py", "tools/test_package_helper.py"):
        return 1, "package"
    if path in ("tools/design_tokens.py", "design/shared/look.css",
                "frontend/mac/Shared/Tokens.swift", "frontend/windows/src/shared/tokens.css"):
        return 2, "colours"
    if path.startswith(("design/", "backend/pages/example/")):
        return 1, "pages-apart example" if path.endswith((".js", ".mjs", ".json")) else "pages-apart colours"
    if path in ("Cargo.toml", "Cargo.lock", "backend/engine/src/shared/database.rs",
                "backend/engine/src/files/clean.rs") or path.startswith("backend/engine/database/"):
        return 3, "regression"
    if path == "backend/engine/tests/whole_way.rs":
        return 2, "whole-way"
    if path.startswith("backend/engine/src/"):
        area = parts[3].removesuffix(".rs")
        if area in ENGINE:
            if area in ("submission", "operations", "execution", "files", "gateway", "bridge", "settings"):
                return 2, area + " whole-way"
            return 1, area
        if area == "shared":
            return 2, "engine-shared whole-way engine"
    if path.startswith("backend/cli/src/"):
        return 1, "cli"
    if path.startswith("backend/shared/"):
        return 2, "shared whole-way cli pages window"
    if path == "backend/pages/tests/window.rs":
        return 1, "window"
    if path.startswith("backend/pages/src/"):
        area = parts[3]
        if "page-" + area in CARGO:
            return 2, f"page-{area} window"
        if area in ("jobs", "projects"):
            return 2, "window"
        return 2, "pages window cli"
    if path.startswith("frontend/windows/src/"):
        return 1, "pages-apart colours" if path.endswith(".css") else "pages-apart typescript"
    if path.startswith("frontend/mac/") and path.endswith(".swift") and path != "frontend/mac/Package.swift":
        return 1, "pages-apart swift"
    return None


def plan(paths, node="edit", rules=False):
    selected, unknown, reasons = set(), [], {}
    tier = 0
    for path in sorted(set(paths)):
        decision = route(path)
        if not decision:
            unknown.append(path)
            continue
        level, checks = decision
        tier = max(level, tier)
        reasons[path] = checks.split() or ["review"]
        selected.update(checks.split())
    if "pages" in selected:
        selected = {name for name in selected if not name.startswith("page-")}
    if rules:
        tier, selected = 1, {"rules"}
    elif node == "release" or tier == 3:
        tier, selected = 3, {"regression"}
    gaps = []
    if "history" in selected:
        gaps.append("History tests use doubles. Check affected native, replay, live and performance behavior separately.")
    if "adapter" in selected:
        gaps.append("Verify the changed build recipe with Builder verify comsolrunner separately.")
    if "regression" in selected and node != "release":
        gaps.append("Host regression includes builds. Review the selection and use --node release or --full.")
    if "swift" in selected:
        gaps.append("Swift syntax only. Verify native types and rendering separately.")
    if "regression" in selected:
        gaps.append("Host regression only. Verify the other platform separately for a release.")
    return {"tier": f"T{tier}", "checks": sorted(selected), "reasons": reasons, "unknown": unknown, "gaps": gaps}
