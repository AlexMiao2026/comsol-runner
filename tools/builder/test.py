"""Plan or run local checks. Preview and discovery do not build, start jobs or contact peers."""

import argparse
from contextlib import contextmanager, redirect_stdout
import json
import os
from pathlib import Path, PureWindowsPath
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host, selection
from builder.checks import Checks, shell_code, termination
from builder.queue_entry import MODES, dispatch, recorded_run, require_caller
from builder.plan import CARGO, CHECKS, DEFERRED, plan, select
from run_history import _outcome
from scratch import scratch
from testing.suites import MANUAL, load


def changed():
    paths = set()
    diff = ["diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--name-only", "-z"]
    for command in ([*diff, "--cached", "--"], [*diff, "--"],
                    ["ls-files", "--others", "--exclude-standard", "-z"]):
        data = subprocess.check_output(["git", *command], cwd=host.ROOT)
        paths.update(os.fsdecode(p) for p in data.split(b"\0") if p)
    return sorted(paths)


def cargo_processes(names):
    """Merge Cargo checks of one package and target into one process with several filters.

    Arguments after "--" must be plain filters. Then the merged process runs the union of the
    separate case sets and each filter keeps its own evidence. An unfiltered check absorbs the
    filters of its target. Any option after "--", such as --ignored, keeps a process of its own.
    """
    groups = {}
    for name in names:
        args = CARGO[name]
        split = args.index("--") if "--" in args else len(args)
        target, tail = args[:split], args[split + 1:]
        plain = not any(arg.startswith("-") for arg in tail)
        group = groups.setdefault(tuple(target) if plain else ("own", name),
                                  {"names": [], "target": target, "filters": [], "tail": [] if plain else tail})
        group["names"].append(name)
        for filter_ in (tail if plain else [arg for arg in tail if not arg.startswith("-")]) or [""]:
            if filter_ not in group["filters"]:
                group["filters"].append(filter_)
    processes = []
    for group in groups.values():
        filters = group["filters"]
        # A whole target runs every case, so the named filters only select evidence.
        tail = group["tail"] or ([] if "" in filters else filters)
        name = " ".join(group["names"])
        if len(name) > 128:
            name = f"{group['names'][0]} and {len(group['names']) - 1} more"
        processes.append({"name": name, "checks": group["names"], "filters": filters,
                          "args": [*group["target"], *(["--", *tail] if tail else [])]})
    return processes


CARGO_TEST = ("cargo", "test", "--locked", "-p")
SWIFT = ("xcrun", "swiftc", "-frontend", "-parse")


def required_cases(process):
    """Cases a process must pass by name, besides the evidence of its filters."""
    required = []
    if "runs" in process["checks"]:
        required.extend(host.worker_cases())
    if "contract" in process["checks"]:
        required.append(host.CONTRACT_CASE)
    return required


def run_cargo(history, process):
    with scratch("comsol-runner", "focus-") as folder:
        return history.run(process["name"], process["name"], *CARGO_TEST, *process["args"],
                           env=host.test_env(folder), filters=process["filters"], checks=process["checks"],
                           required=required_cases(process))


def swift_inputs(paths):
    return sorted(p for p in paths if p.startswith("frontend/mac/") and p.endswith(".swift")
                  and (host.ROOT / p).is_file())


def execute(history, name, paths):
    if name in ("regression", "rules"):
        host.project(history, name == "rules")
    elif name in CARGO:
        run_cargo(history, *cargo_processes([name]))
    elif name in ("pages-apart", "colours", "links", "example"):
        history.inspect(name, name, getattr(host, name.replace("-", "_")))
    elif name == "typescript":
        history.run(name, name, "npm", "run", "check", cwd="frontend/windows")
    elif name == "swift":
        files = swift_inputs(paths)
        if not files:
            raise ValueError("No Swift inputs remain. Review the removed files and affected callers.")
        history.run(name, name, *SWIFT, *files)
    elif name == "workflow":
        host.workflow(history.run)
    elif name in host.PYTHON_SUITES:
        host.python_tests(history.run, name)
    elif name == "bridge-folders":
        history.run(name, name, sys.executable, "-B", "tools/check_bridge.py", "BridgeFolders",
                    validate=host.python_cases)
    elif name == "database":
        # A synthetic SQLite database only. No engine and no COMSOL.
        history.run(name, "the database with 12,000 jobs", sys.executable, "-B", "backend/engine/database/check.py")
    else:
        script = {"history": "test_check_history", "package": "test_package_helper",
                  "scenarios": "test_scenarios"}[name]
        history.run(name, name, sys.executable, "-B", f"tools/{script}.py", validate=host.python_cases)


def stage(checks, deferred=DEFERRED):
    """The recorded stage. Deferred steps run nothing, so they do not make a run focused."""
    run = tuple(name for name in checks if name not in deferred)
    return {("rules",): "rules", ("regression",): "regression"}.get(run, "focused")


def schedule(result, paths):
    """What run_checks does with the selected checks, in its order, with the exact scope of each unit.

    A deferred check runs nothing. Checks of one Cargo process form one unit. A unit starts only after
    each unit it needs passed. Otherwise it is blocked.
    """
    deferred = result["deferred"]
    cargo = [name for name in result["checks"] if name in CARGO and name not in deferred]
    processes = {name: process for process in cargo_processes(cargo) for name in process["checks"]}
    units = []
    for name in result["checks"]:
        if name in deferred:
            units.append({"id": name, "checks": [name], "deferred": True, "needs": []})
        elif name in processes:
            process = processes[name]
            if process["checks"][0] == name:
                split = process["args"].index("--") if "--" in process["args"] else len(process["args"])
                required = [arg for case in required_cases(process) for arg in ("--require", case)]
                units.append({"id": process["name"], "checks": process["checks"], "deferred": False, "needs": [],
                              "process": process, "target": " ".join((*CARGO_TEST, *process["args"][:split])),
                              "filters": [*process["args"][split + 1:], *required]})
        else:
            # Compare the generated contract before its consumer.
            needs = ["contract"] if name == "typescript" and "contract" in result["checks"] else []
            units.append({"id": name, "checks": [name], "deferred": False, "needs": needs,
                          "target": " ".join(SWIFT) if name == "swift" else "",
                          "filters": swift_inputs(paths) if name == "swift" else []})
    return units


@contextmanager
def span(history, spans, name):
    """Record which history steps one unit produced. An interrupted unit keeps no end."""
    spans[name] = [len(history.steps), None]
    yield
    spans[name][1] = len(history.steps)


def run_checks(history, paths, result, spans):
    passed = {}
    try:
        for unit in schedule(result, paths):
            name = unit["id"]
            if unit["deferred"]:
                history.steps.append({"name": name, "status": "deferred"})
                history.update(steps=history.steps)
                continue
            with span(history, spans, name):
                if not all(passed.get(need) for need in unit["needs"]):
                    host.blocked(history, name)
                elif "process" in unit:
                    passed[name] = run_cargo(history, unit["process"])
                else:
                    execute(history, name, paths)
    except KeyboardInterrupt:
        if _outcome(history.returncode) != "cancelled":
            history.returncode = 130
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        history.say("Check failed", [str(error)])
        history.returncode = getattr(error, "returncode", 1)
    skipped = any(step["status"] in ("skipped", "deferred", "blocked") for step in history.steps)
    if history.returncode and _outcome(history.returncode) == "cancelled":
        status = "cancelled"
    else:
        status = "failed" if history.wrong else "partial" if skipped else "passed"
    code = history.returncode or int(status != "passed")
    history.finish(status, **termination(code))
    result.update(status=status, steps=history.report(), **termination(code))
    if history.log:
        result.update(diagnosticRef=history.run_id + ".log", diagnosticsTruncated=False)
    return shell_code(code)


def refusal(result, node):
    """Why run stops before its first check, or None."""
    if result["manual"] or result["unknown"]:
        return "Manual or unmapped paths block the whole selection. Preview and run a separate focused scope."
    if node != "release" and "regression" in result["checks"]:
        return "Host regression runs only with --node release or --full."
    return None


def summary(native, detail, paths, args, node):
    """The public selection of this plan for Builder."""
    named = args.module or args.check or args.rules or node == "release"
    kind = "paths" if args.paths else "module" if named else "worktree"
    flags = (["--rules"] if args.rules else ["--full"] if args.full
             else ["--node release"] if node == "release" else [])
    return selection.summarize(host.ROOT, native, detail, schedule(native, paths),
                               {"kind": kind, "paths": paths, "flags": flags}, refusal(native, node))


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise ValueError(message)


def main(argv=None):
    parser = Parser(description=__doc__, allow_abbrev=False)
    parser.add_argument("action", choices=("plan", "run", "list"))
    scope = parser.add_mutually_exclusive_group()
    scope.add_argument("--paths", nargs="+", action="extend")
    scope.add_argument("--module", nargs="+", action="extend", default=[])
    scope.add_argument("--check", nargs="+", action="extend", default=[])
    scope.add_argument("--rules", action="store_true")
    scope.add_argument("--full", action="store_true")
    parser.add_argument("--mode", choices=MODES, help="Override dispatch without changing coverage")
    parser.add_argument("--reason", help="Optional reason: debug, toolchain, offline or other")
    parser.add_argument("--node", choices=("edit", "commit", "push", "release"), default="edit")
    parser.add_argument("--json", action="store_true", help="JSON is also the default output")
    argv = sys.argv[1:] if argv is None else argv
    args = parser.parse_args(argv)
    if argv[0] != args.action:
        parser.error("Put plan, run or list before all options.")
    if args.action == "run":
        require_caller()
    if args.action == "list":
        suites = load(CHECKS)
        print(json.dumps({"checks": CHECKS, "modules": sorted(suites), "manual": MANUAL,
                          "execution": {key: suite.execution for key, suite in suites.items()}}))
        return 0
    if args.node == "release" and (args.rules or args.check or args.module):
        parser.error("Release requires the host regression.")
    node = "release" if args.full else args.node
    paths = args.paths or ([] if args.rules or args.module or args.check or node == "release" else changed())
    paths = [path.replace("\\", "/").removeprefix("./") for path in paths]
    if any(not p.strip() or PureWindowsPath(p).anchor or ".." in Path(p).parts for p in paths):
        raise ValueError("Use repository-relative paths.")
    paths = sorted({Path(path).as_posix() for path in paths})
    result, detail = select(paths, node, args.rules, modules=args.module, checks=args.check, mode=args.mode,
                            reason=args.reason, platform=sys.platform)
    code = 0
    if args.action == "plan":
        try:
            published = {"selection": summary(result, detail, paths, args, node)}
        except Exception as error:  # The native plan never depends on its summary.
            print(f"Selection withheld. {type(error).__name__}: {error}", file=sys.stderr)
            published = {}
        print(json.dumps({**result, **published}, indent=2))
        return code
    # Read the path first. The queue hands over the receipt and removes the variable from the environment.
    requested = os.environ.pop(selection.VARIABLE, None)
    finish = dispatch("comsolrunner", __file__, argv[1:], receipt=True, execution=result["execution"])
    # Only the Builder worker that asked for a selection records one, before anything runs.
    published, spans = None, {}
    if requested is not None and os.getenv("BUILDER_QUEUE_WORKER") == "1":
        try:
            published = summary(result, detail, paths, args, node)
            selection.publish(requested, published)
        except Exception as error:  # Builder asked for a selection. Without it nothing may run.
            message = f"Cannot record the test selection. {type(error).__name__}: {error}"
            print(json.dumps({"status": "incomplete", "error": message}))
            return 2
    if refusal(result, node):
        result["status"], code = "incomplete", 1
    elif not result["checks"]:
        result["status"] = "review"
    else:
        with redirect_stdout(sys.stderr), recorded_run(
            Checks, host.ROOT, execution=result["execution"], stage=stage(result["checks"], result["deferred"]),
            tier=result["tier"], modules=result["checks"]
        ) as history:
            result.update(runId=history.run_id, steps=history.steps)
            code = run_checks(history, paths, result, spans)
    if finish:
        outcome = {"review": "skipped", "incomplete": "blocked"}.get(result["status"], result["status"])
        # A cancelled run reports no outcomes. Older Builders set no selection and get none.
        reported = ({} if published is None or outcome == "cancelled"
                    else {"outcomes": selection.outcomes(published, result.get("steps", []), spans)})
        finish(outcome, result.get("runId"), review=result["status"] == "review", **reported)
    print(json.dumps(result, indent=2))
    return code


def cli(argv=None):
    try:
        return main(argv)
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(json.dumps({"status": "incomplete", "error": str(error)}))
        return 1


if __name__ == "__main__":
    sys.exit(cli())
