"""Versioned public summary of the native plan, for Builder, which does not know this project's rules.

Steps are the units that `run` executes here, in its order: one per Cargo process and one per other
check, with host regression and the project rules as one unit each. Everything else the plan names is
pending: deferred checks, a consumer whose need is deferred, each duty behind a gap, manual, unmapped and
review-only paths. A run that refuses before its first check has no steps and says why.

    plan.select: native plan + duties, owners, absorbed --+
    test.schedule: units with command scope --------------+--> summarize --> selection (version 1)
    run_checks: spans of history steps per unit ---------------> outcomes --> one state per step
"""

import hashlib
import json
from pathlib import Path
import subprocess
import unicodedata

from builder.host import PYTHON_SUITES
from builder.plan import HOST_CHECKS, family

VERSION = 1
MAX_BYTES = 262_144
MAX_TEXT = 1024
MAX_ITEMS = 4096
# Builder's reader accepts this many consumers on one step.
MAX_CONSUMERS = 512
VARIABLE = "BUILDER_TEST_SELECTION"
# Besides the runner's own code, these decide what is selected and how it is proved.
RULES = ("tools/builder/*.py", "tools/testing/*.py", "tools/testing/modules/*/suite.json")
# What kind of work a unit other than a Cargo process does. Inspections only read files.
KINDS = {
    "pages-apart": "inspect", "colours": "inspect", "links": "inspect", "example": "inspect",
    "typescript": "typecheck", "swift": "parse",
    "workflow": "python", "history": "python", "package": "python", "scenarios": "python",
    "bridge-folders": "python", "database": "python",
    **dict.fromkeys(PYTHON_SUITES, "python"),
    "regression": "regression", "rules": "rules",
}
REVIEW = "No automated check covers these paths. Review them."


def selector(root):
    """Identify the rules by content, so both hosts agree regardless of checkout line endings."""
    digest = hashlib.sha256()
    for name in sorted({path.relative_to(root).as_posix() for pattern in RULES for path in root.glob(pattern)}):
        content = (root / name).read_bytes().replace(b"\r\n", b"\n")
        digest.update(json.dumps([name, len(content)]).encode() + b"\0" + content)
    return digest.hexdigest()


def head(root):
    """The checked-out commit, or None before the first commit."""
    done = subprocess.run(["git", "rev-parse", "--verify", "--quiet", "HEAD"], cwd=root, capture_output=True, text=True)
    if done.returncode:
        return None
    return done.stdout.strip()


class _Scope:
    """Which inputs selected which final check, after regression, pages and local runs absorbed others."""

    def __init__(self, native, detail):
        self.reasons, self.owners, self.absorbed = native["reasons"], detail["owners"], detail["absorbed"]
        self.uses = detail["consumers"]

    def holder(self, check):
        while check in self.absorbed:
            check = self.absorbed[check]
        return check

    def keys(self, checks):
        return [key for key, names in self.reasons.items() if {self.holder(name) for name in names} & set(checks)]

    def covers(self, checks):
        keys = self.keys(checks)
        return sorted({key.removeprefix("module:") if key.startswith("module:") else self.owners[key]
                       for key in keys if not key.startswith("check:")})

    def consumers(self, checks):
        """Who the changed paths behind these checks stand for. Too many to name is the same as none."""
        found = sorted({pair for name, pairs in self.uses.items() if self.holder(name) in checks for pair in pairs})
        return [dict(module=module, kind=kind) for module, kind in found] if len(found) <= MAX_CONSUMERS else []

    def why(self, checks):
        def text(key):
            if key.startswith(("module:", "check:")):
                flag, _, name = key.partition(":")
                return f"--{flag} {name}"
            return f"{key} (module {self.owners[key]})"
        return [text(key) for key in self.keys(checks)]


def _pending(item, scope, **extra):
    """A duty in the summary's words. Checks become the modules that selected them."""
    found = dict(id=item["id"], kind=item["kind"], reason=extra.pop("reason", item["reason"]))
    for key in ("host", "paths"):
        if key in item:
            found[key] = item[key]
    covers = sorted({*item.get("covers", ()), *scope.covers(item.get("checks", ()))})
    if covers:
        found["covers"] = covers
    found.update(extra)
    return found


def summarize(root, native, detail, units, request, refused=None):
    """State the native plan without changing it.

    `units` come from the runner's schedule. `request` holds the source kind and paths and the flags of a
    request without inputs. `refused` is the reason `run` stops before its first check.
    """
    scope = _Scope(native, detail)
    duties = {item["id"]: item for item in detail["duties"]}
    notes = [item["reason"] for item in detail["duties"] if item["kind"] == "note"]
    steps, pending, held = [], [], set()
    for unit in units:
        name, checks = unit["id"], unit["checks"]
        if unit["deferred"]:
            if name not in duties:
                raise ValueError(f"No duty states why {name} is deferred")
            pending.append(_pending(duties.pop(name), scope))
            held.add(name)
            continue
        covers = scope.covers(checks)
        blocked = [need for need in unit["needs"] if need in held]
        if refused:
            pending.append(dict(id=name, kind="deferred", reason="Not run: " + refused,
                                **({"covers": covers} if covers else {})))
        elif blocked:
            # The runner records such a consumer as blocked without starting it.
            need = next(item for item in pending if item["id"] == blocked[0])
            pending.append(dict({key: need[key] for key in ("kind", "host") if key in need}, id=name,
                                reason=f"Runs only after {need['id']}, which is not run here. {need['reason']}",
                                **({"covers": covers} if covers else {})))
            held.add(name)
        else:
            reasons = scope.why(checks)
            if native["retained"] and name == "regression":
                reasons.append("Host regression replaces " + ", ".join(native["retained"]))
            reasons += notes or ([] if reasons else request["flags"])
            consumers = scope.consumers(checks)
            steps.append(dict(id=name, kind="cargo" if "process" in unit else KINDS[name],
                              host=_host(checks), target=unit["target"], filters=unit["filters"],
                              needs=list(unit["needs"]), covers=covers, reasons=reasons,
                              **({"consumers": consumers} if consumers else {})))
    closing = {step["id"]: step for step in steps}
    for item in duties.values():
        if item["kind"] == "note":
            continue
        # What a selected step closes is a reason for that step, not work left after it.
        if item.get("by") in closing:
            closing[item["by"]]["reasons"].append(item["reason"])
        else:
            pending.append(_pending(item, scope))
    pending += [dict(id="unmapped:" + path, kind="unmapped", paths=[path], reason="No module owns this path")
                for path in native["unknown"]]
    review = sorted(key for key, names in native["reasons"].items() if names == ["review"])
    if review:
        pending.append(dict(id="review", kind="review", paths=review, reason=REVIEW))
    # This checkout is its own Git top level, also as a linked worktree.
    selection = dict(version=VERSION, project="comsolrunner", root=".",
                     source=dict(kind=request["kind"], paths=request["paths"], base=None, head=head(root)),
                     selector=selector(root), steps=steps, pending=pending)
    check(selection)
    return selection


def _host(checks):
    """A unit is tied to a host only if each of its checks is."""
    families = {family(HOST_CHECKS[name]) if name in HOST_CHECKS else "any" for name in checks}
    return families.pop() if len(families) == 1 else "any"


def _text(value):
    return (isinstance(value, str) and len(value) <= MAX_TEXT
            and not any(unicodedata.category(char) == "Cc" for char in value))


def _label(value):
    return _text(value) and bool(value.strip())


def _path(value):
    return _text(value) and "\\" not in value and all(part not in ("", ".", "..") for part in value.split("/"))


def check(selection):
    """Refuse what Builder's reader would reject, before a run starts. Returns the compact bytes."""
    lists = [step[key] for step in selection["steps"] for key in ("filters", "needs", "covers", "reasons")]
    lists += [item.get("covers", []) for item in selection["pending"]]
    paths = [selection["source"]["paths"], *(item["paths"] for item in selection["pending"] if "paths" in item)]
    if any(len(items) > MAX_ITEMS for items in [selection["steps"], selection["pending"], *lists, *paths]):
        raise ValueError(f"A selection list exceeds {MAX_ITEMS} items")
    if any(len(set(items)) != len(items) for items in paths):
        raise ValueError("Repeated selection path")
    # As in Builder's reader, a step may share its ID with a pending item on another host.
    ids = [[item["id"] for item in selection[key]] for key in ("steps", "pending")]
    if any(len(items) != len(set(items)) for items in ids):
        raise ValueError("Repeated selection step or pending ID")
    ids = [*ids[0], *ids[1]]
    for step in selection["steps"]:
        pairs = [(item["module"], item["kind"]) for item in step.get("consumers", ())]
        if len(pairs) > MAX_CONSUMERS or len(set(pairs)) != len(pairs):
            raise ValueError(f"Step {step['id']} must name at most {MAX_CONSUMERS} unique consumers")
    lists += [[value for item in step.get("consumers", ()) for value in (item["module"], item["kind"])]
              for step in selection["steps"]]
    labels = [*(value for items in lists for value in items), *ids,
              *(item["reason"] for item in selection["pending"])]
    if (not all(map(_label, labels)) or not all(_path(path) for items in paths for path in items)
            or not all(_text(step["target"]) for step in selection["steps"])):
        raise ValueError("A step, path or reason is empty, longer than 1,024 characters or unprintable")
    data = json.dumps(selection, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    if len(data) > MAX_BYTES:
        raise ValueError(f"{len(data)} bytes exceed {MAX_BYTES}")
    return data


def publish(path, selection):
    """Record what this run will attempt before it starts. A run that cannot say so must not start."""
    if not Path(path).is_absolute():
        raise ValueError(f"{VARIABLE} must be an absolute path")
    data = check(selection)
    with open(path, "xb") as stream:
        stream.write(data)


# The first of these among a unit's history steps names its state.
WORSE = ("cancelled", "failed")


def state(steps, span):
    """The final state of one unit from the history steps it produced.

    A unit that never started was skipped. One that raised failed. One without any history step did not run.
    Some passed steps beside skipped, deferred or blocked ones make a partial unit.
    """
    if span is None:
        return "skipped"
    start, end = span
    if end is None:
        return "failed"
    found = [step["status"] for step in steps[start:end]]
    if not found:
        return "skipped"
    if all(status == "passed" for status in found):
        return "passed"
    worst = next((status for status in WORSE if status in found), None)
    if worst:
        return worst
    return "partial" if "passed" in found else found[0]


def outcomes(selection, steps, spans):
    """One outcome per selected step. This runner reuses no evidence, so there is never a `from`."""
    return [dict(id=step["id"], state=state(steps, spans.get(step["id"]))) for step in selection["steps"]]
