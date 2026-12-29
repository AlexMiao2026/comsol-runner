"""Select the affected behavior and only the consumers that exercise its boundary."""

from testing.suites import load, route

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


def plan(paths, node="edit", rules=False, *, modules=(), checks=()):
    suites = load(CHECKS)
    selected, unknown, reasons = set(), [], {}
    tier = 0
    for name in modules:
        if name not in suites:
            raise ValueError(f"Unknown test module: {name}")
        suite = suites[name]
        tier = max(suite.tier, tier)
        selected.update(suite.checks)
        reasons["module:" + name] = suite.checks
    for name in checks:
        if name not in CHECKS or name in ("rules", "regression"):
            raise ValueError(f"Unknown focused check: {name}. Use --rules or --full for host checks.")
        tier = max(tier, min(suite.tier for suite in suites.values() if name in suite.checks))
        selected.add(name)
        reasons["check:" + name] = [name]
    if "swift" in selected:
        raise ValueError("Use --paths to select Swift source files.")
    for path in sorted(set(paths)):
        decision = route(path, suites)
        if not decision:
            unknown.append(path)
            continue
        level, names = decision
        tier = max(level, tier)
        reasons[path] = names or ["review"]
        selected.update(names)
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
