"""Select the affected behavior and only the consumers that exercise its boundary."""

from builder.queue_entry import execution
from testing.suites import MANUAL, load, route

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
CHECKS = sorted([*CARGO, "adapter", "pages-apart", "colours", "links", "example", "swift", "typescript",
                 "workflow", "history", "package", "scenarios", "rules", "regression"])


def plan(paths, node="edit", rules=False, *, modules=(), checks=(), mode=None, reason=None):
    suites = load(CHECKS)
    selected, unknown, reasons = set(), [], {}
    manual = {}
    preferences = []
    tier = 0
    for name in modules:
        if name not in suites:
            raise ValueError(f"Unknown test module: {name}")
        suite = suites[name]
        tier = max(suite.tier, tier)
        preferences.append(suite.execution["preferredMode"])
        selected.update(suite.checks)
        reasons["module:" + name] = suite.checks
    for name in checks:
        if name not in CHECKS or name in ("rules", "regression"):
            raise ValueError(f"Unknown focused check: {name}. Use --rules or --full for host checks.")
        tier = max(tier, min(suite.tier for suite in suites.values() if name in suite.checks))
        owner = suites.get(name)
        preferences.append(owner.execution["preferredMode"] if owner and name in owner.checks else "standard")
        selected.add(name)
        reasons["check:" + name] = [name]
    if "swift" in selected:
        raise ValueError("Use --paths to select Swift source files.")
    for path in sorted(set(paths)):
        if path in MANUAL:
            manual[path] = MANUAL[path]
            reasons[path] = ["manual"]
            continue
        decision = route(path, suites)
        if not decision:
            unknown.append(path)
            continue
        level, names, preferred = decision
        preferences.append(preferred)
        tier = max(level, tier)
        reasons[path] = names or ["review"]
        selected.update(names)
    if "pages" in selected:
        selected = {name for name in selected if not name.startswith("page-")}
    if rules:
        tier, selected = 1, {"rules"}
    elif node == "release" or tier == 3:
        tier, selected = 3, {"regression"}
    if unknown or manual or rules or tier == 3:
        preferences = ["standard"]
    gaps = list(dict.fromkeys(manual.values()))
    if any(path.startswith("tools/login.") for path in paths):
        gaps.append("Shared tests cover login consumers. Verify installation separately with approval.")
    if "scenarios" in selected:
        gaps.append("Scenario unit checks do not build the lab, run replay jobs or solve models.")
    if any(name in CARGO and CARGO[name][0] == "comsolq-engine" for name in selected):
        gaps.append("Focused Cargo checks omit the replay executable. Use explicit host regression for replay.")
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
    return {"tier": f"T{tier}", "checks": sorted(selected), "reasons": reasons, "unknown": unknown,
            "manual": manual, "gaps": gaps, "execution": execution(preferences, mode, reason)}
