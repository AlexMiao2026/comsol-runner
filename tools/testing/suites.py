"""Read project suites. Only the native runner owns executable commands."""

from dataclasses import dataclass
import json
from pathlib import Path, PureWindowsPath
import re

from builder.queue_entry import preference


MODULES = Path(__file__).with_name("modules")

# Name individual inputs so new scripts still require a selection decision.
MANUAL = {
    "backend/engine/src/restart_probe.rs": "The Windows restart probe uses a temporary scheduled task and a real solve.",
    **{f"research/{name}.py": "Research analysis reads private run logs. Review the data scope first."
       for name in ("measure_alarms", "measure_history")},
    **{f"research/{name}.py": "Memory research runs real Windows solves. Review solver use and outputs first."
       for name in ("memory_cases", "memory_request")},
    **{f"tools/desktop/{name}": "Desktop measurements need an isolated performance session on the target host."
       for name in ("Energy.cs", "page.mjs", "sample.m", "sample.ps1")},
    **{f"tools/python_jobs/{name}.py": "Verify real Python jobs separately with approved hosts and isolated queues."
       for name in ("check", "dual", "field_ops", "probe", "science")},
    **{f"tools/python_bench/{name}.py": "Run Python benchmarks separately with an isolated queue and idle hosts."
       for name in ("run", "workload")},
}


# A deferred gap is closed by another run, such as host regression. A manual one needs a person's decision.
GAP_KINDS = ("deferred", "manual")


@dataclass(frozen=True)
class Suite:
    id: str
    priority: int
    tier: int
    checks: list[str]
    patterns: list[re.Pattern]
    execution: dict
    # Work the selected checks cannot prove, such as prepared programs, a test feature or another host,
    # as (kind, text) pairs.
    gaps: tuple[tuple[str, str], ...] = ()


def _pattern(path):
    if (not isinstance(path, str) or not path.strip() or PureWindowsPath(path).anchor
            or "\\" in path or any(p in ("", ".", "..") for p in path.split("/"))):
        raise ValueError(f"Expected a repository-relative glob: {path!r}")
    regex = re.escape(path).replace(r"\*\*/", "(?:.*/)?").replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
    return re.compile(regex)


def load(checks, root=MODULES):
    suites = {}
    for file in sorted(root.glob("*/suite.json")):
        data = json.loads(file.read_text(encoding="utf-8"))
        name = file.parent.name
        if (not isinstance(data, dict) or data.get("id") != name or not re.fullmatch("[a-z][a-z0-9_-]*", name)
                or data.get("version") != 1 or type(data["version"]) is not int):
            raise ValueError(f"Invalid suite identity or version in {file}")
        paths, names, gaps = data.get("paths"), data.get("checks"), data.get("gaps", [])
        tier, priority = data.get("tier"), data.get("priority", 0)
        if (not isinstance(paths, list) or not paths or not isinstance(names, list) or not names
                or not all(isinstance(key, str) and key in checks and key != "rules" for key in names)
                or len(names) != len(set(names)) or type(tier) is not int or tier not in (1, 2, 3)
                or type(priority) is not int or (tier == 3) != (names == ["regression"])
                or ("regression" in names and tier != 3)):
            raise ValueError(f"Invalid paths, checks or tier in {file}")
        if not isinstance(gaps, list) or not all(
                isinstance(gap, dict) and set(gap) == {"kind", "text"} and gap["kind"] in GAP_KINDS
                and isinstance(gap["text"], str) and gap["text"].strip() for gap in gaps):
            raise ValueError(f"Invalid gaps in {file}")
        suites[name] = Suite(name, priority, tier, names, [_pattern(path) for path in paths],
                             preference(data.get("execution", {})), tuple((gap["kind"], gap["text"]) for gap in gaps))
    missing = set(checks) - {"rules"} - {n for suite in suites.values() for n in suite.checks}
    if missing:
        raise ValueError(f"No suite declares checks: {sorted(missing)}")
    return suites


def review(path):
    return path.endswith(".md") or path in (".gitignore", ".gitattributes") or path.startswith("design/previews/")


def owner(path, suites):
    """The suite that owns a path, or None. Review-only paths have no owner."""
    if review(path):
        return None
    matches = [suite for suite in suites.values() if any(p.fullmatch(path) for p in suite.patterns)]
    if not matches:
        return None
    # A specific file such as database/check.py takes precedence over its directory.
    match = max(matches, key=lambda suite: suite.priority)
    if sum(suite.priority == match.priority for suite in matches) > 1:
        raise ValueError(f"Ambiguous module declarations for {path}")
    return match


def route(path, suites):
    match = owner(path, suites)
    if match:
        return match.tier, match.checks, match.execution["preferredMode"]
    return (0, [], "standard") if review(path) else None
