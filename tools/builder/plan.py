"""Select the affected behavior and only the consumers that exercise its boundary."""

import sys

from builder.host import PYTHON_SUITES, REPLAY_FILES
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
                 *PYTHON_SUITES, "rules", "regression"})

REGRESSION = "explicit host regression (tools/builder/test.py run --full)"
# Focused runs skip replay. Only edits to REPLAY_FILES also defer it.
REPLAY = {
    "runs": f"Worker replay cases in runs::worker are ignored here. They run in {REGRESSION}.",
    "submission": f"Submission replay cases are ignored here. They run in {REGRESSION}.",
    "execution": f"Remote execution replay cases are ignored here. They run in {REGRESSION}.",
    "engine": f"The engine sizing replay case is ignored here. It runs in {REGRESSION}.",
    "engine-shared": f"The shared door replay case is ignored here. It runs in {REGRESSION}.",
}
# Checks that compare a contract the backend generates for a window.
CONTRACTS = ("contract",)
# Page views and shared messages reach both native windows.
WIRE = ("backend/shared/", "backend/pages/src/")


# Builder names hosts by family. A check for several Unix systems needs one of them.
FAMILIES = {"win32": "windows", "darwin": "macos", "linux": "unix"}
OTHER_RELEASE_HOST = {"darwin": "windows", "win32": "macos"}


def family(platforms):
    names = {FAMILIES[key] for key in platforms}
    return names.pop() if len(names) == 1 else "unix"


def plan(paths, node="edit", rules=False, *, modules=(), checks=(), mode=None, reason=None, platform=sys.platform):
    """The native plan. `select` also says what each of its gaps is for the public summary."""
    return select(paths, node, rules, modules=modules, checks=checks, mode=mode, reason=reason, platform=platform)[0]


def select(paths, node="edit", rules=False, *, modules=(), checks=(), mode=None, reason=None, platform=sys.platform):
    """Return the native plan and its details: each duty with an ID and kind, in the order of the gaps,
    the module that owns each path and the check that absorbed each check it replaced.

    A duty of kind "note" describes the selected scope and is not work left to do.
    """
    suites = load(CHECKS)
    selected, unknown, reasons = set(), [], {}
    manual = {}
    preferences, obligations = [], []
    owners, absorbed, consumers = {}, {}, {}
    tier = 0

    def duty(key, kind, text, **fields):
        return dict(id=key, kind=kind, reason=text, **fields)

    def select_suite(suite, source):
        nonlocal tier
        tier = max(suite.tier, tier)
        preferences.append(suite.execution["preferredMode"])
        selected.update(suite.checks)
        reasons[source] = list(suite.checks)
        obligations.extend(duty(f"gap:{suite.id}:{index}", kind, text, covers=[suite.id])
                           for index, (kind, text) in enumerate(suite.gaps, 1))

    for name in modules:
        if name not in suites:
            raise ValueError(f"Unknown test module: {name}")
        select_suite(suites[name], "module:" + name)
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
    inputs = sorted(set(paths))
    for path in inputs:
        if path in MANUAL:
            manual[path] = MANUAL[path]
            reasons[path] = ["manual"]
            continue
        suite = owner(path, suites)
        if suite:
            owners[path] = suite.id
            select_suite(suite, path)
            for name in suite.checks:
                consumers.setdefault(name, set()).update(uses(suites, suite, name, path))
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
            obligations.append(duty(check, "host",
                                    f"{check} requires {hosts}. This host cannot verify it, even in regression.",
                                    host=family(platforms), checks=[check]))
        elif check.startswith("runs-"):
            selected.remove(check)
            selected.add("runs")
            absorbed[check] = "runs"
    if "pages" in selected:
        absorbed.update((name, "pages") for name in selected if name.startswith("page-"))
        selected = {name for name in selected if not name.startswith("page-")}
    # Host regression replaces a focused selection. Keep what it replaced and what it cannot verify.
    retained = []
    if rules:
        tier, selected = 1, {"rules"}
    elif node == "release" or tier == 3:
        kept = selected & {"adapter", *deferred}
        retained = sorted(selected - kept - {"regression"})
        absorbed.update((name, "regression") for name in retained)
        tier, selected = 3, {"regression", *kept}
    focused = set(retained) | selected
    if unknown or manual or rules or tier == 3:
        preferences = ["standard"]
    duties = [duty("manual:" + path, "manual", text, paths=[path]) for path, text in manual.items()]
    if node == "release" and not (paths or modules or checks):
        duties.append(duty("note:full-scope", "note",
                           "No path list was given, so this full run certifies no particular change. "
                           "Use --paths <files> --node release to keep each path's obligations."))
    login = [path for path in inputs if path.startswith("tools/login.")]
    if login:
        duties.append(duty("gap:login", "manual",
                           "Shared tests cover login consumers. Verify installation separately with approval.",
                           paths=login))
    if "scenarios" in focused:
        # Host regression reruns only the unit checks. An approved lab build closes this.
        duties.append(duty("gap:scenario-lab", "manual",
                           "Scenario unit checks do not build the lab, run replay jobs or solve models.",
                           checks=["scenarios"]))
    if "replay" in selected:
        duties.append(duty("replay", "deferred",
                           f"Replay is deferred, so this run stays partial until {REGRESSION} passes.",
                           checks=["replay"]))
    duties.extend(duty("replay:" + name, "deferred", text, checks=[name])
                  for name, text in REPLAY.items() if name in selected)
    # A duty with `by` is closed by that step when it runs, and otherwise stays pending.
    closes = {"by": "regression"} if "regression" in selected else {}
    duties.extend(dict(item, **closes) if item["kind"] == "deferred" else item for item in obligations)
    wire = [path for path in inputs if path.startswith(WIRE) and "window" in reasons.get(path, ())]
    if wire:
        duties.append(duty("gap:page-fields", "manual",
                           "Page views and shared messages reach both windows. If a field changed, "
                           "run the Windows contract test and the Mac bridge build on their hosts.", paths=wire))
    windows = [path for path in inputs if path.startswith("frontend/windows/")]
    if windows and "regression" in selected:
        duties.append(duty("gap:windows-frontend", "host",
                           "Use a Windows host for Tauri tests, generated contracts and the Vite build.",
                           host="windows", paths=windows, **(closes if platform == "win32" else {})))
    mac = [path for path in inputs if path.startswith("frontend/mac/")]
    if mac and "regression" in selected:
        duties.append(duty("gap:mac-app", "host", "Use a Mac for the native bridge and app build.",
                           host="macos", paths=mac, **(closes if platform == "darwin" else {})))
    if "history" in selected:
        duties.append(duty("gap:history-doubles", "manual",
                           "History tests use doubles. Check affected native, replay, live and "
                           "performance behavior separately.", checks=["history"]))
    if "adapter" in selected:
        duties.append(duty("adapter", "deferred",
                           "Verify the changed build recipe with Builder verify comsolrunner separately.",
                           checks=["adapter"]))
    if "regression" in selected and node != "release":
        duties.append(duty("gap:release", "review",
                           "Host regression includes builds. Review the selection and use --node release "
                           "or --full.", checks=["regression"]))
    if "swift" in selected:
        duties.append(duty("gap:swift-native", "manual",
                           "Swift syntax only. Verify native types and rendering separately.", checks=["swift"]))
    if "regression" in selected:
        other = OTHER_RELEASE_HOST.get(platform)
        duties.append(duty("gap:other-platform", "host",
                           "Host regression only. Verify the other platform separately for a release.",
                           **({"host": other} if other else {})))
    # Several paths may select the same suite. Each duty stays once, in the order of its first mention.
    unique = {}
    for item in duties:
        unique.setdefault(item["id"], item)
    duties = list(unique.values())
    native = {"tier": f"T{tier}", "checks": sorted(selected), "retained": retained, "reasons": reasons,
              "deferred": sorted(deferred | (selected & set(DEFERRED))),
              "unknown": unknown, "manual": manual, "gaps": list(dict.fromkeys(item["reason"] for item in duties)),
              "execution": execution(preferences, mode, reason)}
    return native, {"duties": duties, "owners": owners, "absorbed": absorbed, "consumers": consumers}


def uses(suites, suite, name, path):
    """Who a check selected by a changed path stands for, as (module, kind) pairs, from the suite declarations.

    The owning suite is the owner. A host check is a platform consumer and a contract check a shared
    contract. Another module whose own check runs here, and whose paths do not include this one, uses it.
    """
    found = {(suite.id, "owner")}
    home = suites.get(name)
    if name in HOST_CHECKS:
        found.add((name, "platform"))
    if name in CONTRACTS:
        found.add((name, "contract"))
    elif home and name in home.checks and home.id != suite.id and not any(p.fullmatch(path) for p in home.patterns):
        found.add((home.id, "imports"))
    return found
