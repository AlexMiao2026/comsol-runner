"""Plan or run local checks. Preview and discovery do not build, start jobs or contact peers."""

import argparse
from contextlib import redirect_stdout
import json
import os
from pathlib import Path, PureWindowsPath
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host
from builder.checks import Checks
from builder.plan import CARGO, CHECKS, plan
from scratch import scratch
from testing.suites import load


def changed():
    paths = set()
    diff = ["diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--name-only", "-z"]
    for command in ([*diff, "--cached", "--"], [*diff, "--"],
                    ["ls-files", "--others", "--exclude-standard", "-z"]):
        data = subprocess.check_output(["git", *command], cwd=host.ROOT)
        paths.update(os.fsdecode(p) for p in data.split(b"\0") if p)
    return sorted(paths)


def execute(history, name, paths):
    if name in ("regression", "rules"):
        host.project(history, name == "rules")
    elif name in CARGO:
        with scratch("comsol-runner", "focus-") as folder:
            history.run(name, name, "cargo", "test", "--locked", "-p", *CARGO[name],
                        env=host.test_env(folder), require_cases=True)
    elif name in ("pages-apart", "colours", "links", "example"):
        history.inspect(name, name, getattr(host, name.replace("-", "_")))
    elif name == "typescript":
        history.run(name, name, "npm", "run", "check", cwd="frontend/windows")
    elif name == "swift":
        files = sorted(p for p in paths if p.startswith("frontend/mac/") and p.endswith(".swift")
                       and (host.ROOT / p).is_file())
        if not files:
            raise ValueError("No Swift inputs remain. Review the removed files and affected callers.")
        history.run(name, name, "xcrun", "swiftc", "-frontend", "-parse", *files)
    else:
        script = {"workflow": "builder/test_plan", "history": "test_check_history",
                  "package": "test_package_helper", "scenarios": "test_scenarios"}[name]
        history.run(name, name, sys.executable, "-B", f"tools/{script}.py")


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
    parser.add_argument("--node", choices=("edit", "commit", "push", "release"), default="edit")
    parser.add_argument("--json", action="store_true", help="JSON is also the default output")
    args = parser.parse_args(argv)
    finish = None
    if args.action == "run":
        options = sys.argv[2:] if argv is None else argv[1:]
        from builder.queue_entry import dispatch
        finish = dispatch("comsolrunner", __file__, options, receipt=True)
    if args.action == "list":
        print(json.dumps({"checks": CHECKS, "modules": sorted(load(CHECKS))}))
        return 0
    if args.node == "release" and (args.rules or args.check or args.module):
        parser.error("Release requires the host regression.")
    node = "release" if args.full else args.node
    paths = args.paths or ([] if args.rules or args.module or args.check or node == "release" else changed())
    paths = [path.replace("\\", "/").removeprefix("./") for path in paths]
    if any(not p.strip() or PureWindowsPath(p).anchor or ".." in Path(p).parts for p in paths):
        raise ValueError("Use repository-relative paths.")
    paths = sorted({Path(path).as_posix() for path in paths})
    result = plan(paths, node, args.rules, modules=args.module, checks=args.check)
    code = 0
    if args.action == "run":
        if node != "release" and (result["unknown"] or "regression" in result["checks"]):
            result["status"], code = "incomplete", 1
        elif not result["checks"]:
            result["status"] = "review"
        else:
            stage = {("rules",): "rules", ("regression",): "regression"}.get(tuple(result["checks"]), "focused")
            with redirect_stdout(sys.stderr), Checks(
                host.ROOT, stage=stage, tier=result["tier"], modules=result["checks"]
            ) as history:
                result.update(runId=history.run_id, steps=history.steps)
                for name in result["checks"]:
                    if name == "adapter":
                        history.steps.append({"name": name, "status": "deferred"})
                        history.update(steps=history.steps)
                    else:
                        execute(history, name, paths)
                skipped = any(step["status"] in ("skipped", "deferred") for step in history.steps)
                status = "failed" if history.wrong else "partial" if skipped else "passed"
                code = int(status != "passed")
                history.finish(status, exitCode=code)
                result.update(status=status)
        if finish:
            outcome = {"review": "skipped", "incomplete": "blocked"}.get(result["status"], result["status"])
            finish(outcome, result.get("runId"), review=result["status"] == "review")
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
