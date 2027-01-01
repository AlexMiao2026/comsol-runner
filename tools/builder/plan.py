"""Select the affected behavior and only the consumers that exercise its boundary."""

import sys

from builder.host import REPLAY_FILES
from builder.queue_entry import execution
from testing.suites import MANUAL, load, owner, review

# Gateway has only replay cases, so it has no focused filter. See REPLAY.
ENGINE = {
    "schedule": "lib", "memory": "lib", "relay": "lib", "runs": "lib",
    "bridge": "bin", "engine": "bin", "execution": "bin", "files": "bin",
    "operations": "bin", "queue": "bin", "settings": "bin", "submission": "bin",
}

# Only test binaries with matching cases may have a filter.
CARGO = {
    **{name: ["comsolq-engine", *(["--lib"] if target == "lib" else ["--bin", "comsolq-engine"]),
              "--", name + "::"] for name, target in ENGINE.items()},
    "engine-shared": ["comsolq-engine", "--bin", "comsolq-engine", "--", "shared::"],
    "contract": ["comsol-runner-windows", "--test", "contract"],
    "whole-way": ["comsolq-engine", "--test", "whole_way"],
    "cli": ["comsolq", "--bin", "comsolq"],
    "shared": ["comsolq-shared", "--lib"],
    "pages": ["comsolq-pages", "--lib"],
    "window": ["comsolq-pages", "--test", "window"],
    **{"page-" + page: ["comsolq-pages", "--lib", "--", page + "::"]
       for page in ("queue", "files", "settings")},
    # The frame's library tests open Jobs, Projects and the other pages through window.rs.
    "page-frame": ["comsolq-pages", "--lib", "--", "window::"],
}
# Selected but not run: the run stays partial until this work is verified separately.
DEFERRED = ("adapter", "replay")
HOST_CHECKS = {
    "runs-windows": ("win32",),
    "runs-mac": ("darwin",),
    "runs-linux": ("linux",),
    "runs-unix": ("darwin", "linux"),
    "contract": ("win32",),
}
CHECKS = sorted({*CARGO, *HOST_CHECKS, *DEFERRED, "pages-apart", "colours", "links", "example", "swift",
                 "typescript", "workflow", "history", "package", "scenarios", "bridge-folders", "database",
                 "rules", "regression"})

REGRESSION = "explicit host regression (tools/builder/test.py run --full)"
# Focused runs skip replay. Only edits to REPLAY_FILES also defer it.
REPLAY = {
    "runs": f"Worker replay cases in runs::worker are ignored here. They run in {REGRESSION}.",
    "submission": f"Submission replay cases are ignored here. They run in {REGRESSION}.",
    "execution": f"Remote execution replay cases are ignored here. They run in {REGRESSION}.",
    "engine": f"The engine sizing replay case is ignored here. It runs in {REGRESSION}.",
    "engine-shared": f"The shared door replay case is ignored here. It runs in {REGRESSION}.",
}
# Page views and shared messages reach both native windows.
WIRE = ("backend/shared/", "backend/pages/src/")


def plan(paths, node="edit", rules=False, *, modules=(), checks=(), mode=None, reason=None, platform=sys.platform):
    suites = load(CHECKS)
    selected, unknown, reasons = set(), [], {}
    manual = {}
    preferences, obligations = [], []
    tier = 0

    def select(suite, source):
        nonlocal tier
        tier = max(suite.tier, tier)
        preferences.append(suite.execution["preferredMode"])
        selected.update(suite.checks)
        reasons[source] = list(suite.checks)
        obligations.extend(suite.gaps)

    for name in modules:
        if name not in suites:
            raise ValueError(f"Unknown test module: {name}")
        select(suites[name], "module:" + name)
    for name in checks:
        if name not in CHECKS or name in ("rules", "regression"):
            raise ValueError(f"Unknown focused check: {name}. Use --rules or --full for host checks.")
        tier = max(tier, min(suite.tier for suite in suites.values() if name in suite.checks))
        home = suites.get(name)
        preferences.append(home.execution["preferredMode"] if home and name in home.checks else "standard")
        selected.add(name)
        reasons["check:" + name] = [name]
    if "swift" in selected:
        raise ValueError("Use --paths to select Swift source files.")
    for path in sorted(set(paths)):
        if path in MANUAL:
            manual[path] = MANUAL[path]
            reasons[path] = ["manual"]
            continue
        suite = owner(path, suites)
        if suite:
            select(suite, path)
            if path in REPLAY_FILES and "replay" not in reasons[path]:
                selected.add("replay")
                reasons[path].append("replay")
        elif review(path):
            preferences.append("standard")
            reasons[path] = ["review"]
        else:
            unknown.append(path)
    deferred = set()
    for check, platforms in HOST_CHECKS.items():
        if check not in selected:
            continue
        if platform not in platforms:
            deferred.add(check)
            labels = {"win32": "Windows", "darwin": "macOS", "linux": "Linux"}
            hosts = " or ".join(labels[key] for key in platforms)
            obligations.append(f"{check} requires {hosts}. This host cannot verify it, even in regression.")
        elif check.startswith("runs-"):
            selected.remove(check)
            selected.add("runs")
    if "pages" in selected:
        selected = {name for name in selected if not name.startswith("page-")}
    # Host regression replaces a focused selection. Keep what it replaced and what it cannot verify.
    retained = []
    if rules:
        tier, selected = 1, {"rules"}
    elif node == "release" or tier == 3:
        kept = selected & {"adapter", *deferred}
        retained = sorted(selected - kept - {"regression"})
        tier, selected = 3, {"regression", *kept}
    focused = set(retained) | selected
    if unknown or manual or rules or tier == 3:
        preferences = ["standard"]
    gaps = list(dict.fromkeys(manual.values()))
    if node == "release" and not (paths or modules or checks):
        gaps.append("No path list was given, so this full run certifies no particular change. "
                    "Use --paths <files> --node release to keep each path's obligations.")
    if any(path.startswith("tools/login.") for path in paths):
        gaps.append("Shared tests cover login consumers. Verify installation separately with approval.")
    if "scenarios" in focused:
        gaps.append("Scenario unit checks do not build the lab, run replay jobs or solve models.")
    if "replay" in selected:
        gaps.append(f"Replay is deferred, so this run stays partial until {REGRESSION} passes.")
    gaps.extend(text for name, text in REPLAY.items() if name in selected)
    gaps.extend(obligations)
    if any(path.startswith(WIRE) and "window" in reasons.get(path, ()) for path in paths):
        gaps.append("Page views and shared messages reach both windows. If a field changed, run the Windows "
                    "contract test and the Mac bridge build on their hosts.")
    if any(path.startswith("frontend/windows/") for path in paths) and "regression" in selected:
        gaps.append("Use a Windows host for Tauri tests, generated contracts and the Vite build.")
    if any(path.startswith("frontend/mac/") for path in paths) and "regression" in selected:
        gaps.append("Use a Mac for the native bridge and app build.")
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
    return {"tier": f"T{tier}", "checks": sorted(selected), "retained": retained, "reasons": reasons,
            "deferred": sorted(deferred | (selected & set(DEFERRED))),
            "unknown": unknown, "manual": manual, "gaps": list(dict.fromkeys(gaps)),
            "execution": execution(preferences, mode, reason)}
