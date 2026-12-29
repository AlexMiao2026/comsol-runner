"""Plan or run the two-computer acceptance exercise. With no action flag, print the plan only."""
import argparse
import copy
import json
import os
import subprocess
import sys
import tempfile
import traceback
from dataclasses import asdict
from datetime import datetime, timezone
from pathlib import Path

from builder.checks import Checks
from builder.queue_entry import execution, recorded_run, require_caller
from scenarios import audit, catalog, extended, flow
from scenarios.lab import Lab
from scenarios.node import TARGET, atomic


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--run", action="store_true", help="Build and run the selected scenarios")
    action.add_argument("--build-only", action="store_true", help="Prepare private lab binaries for an SSH peer")
    parser.add_argument("--group", choices=list(catalog.GROUPS), help="Run only this part of the workload")
    parser.add_argument("--full", action="store_true", help="Include project checks, shuffled mix, pressure and 8h soak")
    parser.add_argument("--seed", type=int, help="Shuffle independent submissions in the mix")
    parser.add_argument("--pace", type=float, default=None, help="Replay duration factor, 0.01 to 1 (default 0.05)")
    parser.add_argument("--soak-hours", type=float, help="Append a separate long-running replay queue")
    parser.add_argument("--ssh", metavar="ALIAS", help="Opt in to a prebuilt remote test helper")
    parser.add_argument("--checkout", help="Peer checkout relative to its login folder, or absolute")
    parser.add_argument("--allow-remote-comsol", metavar="ALIAS",
                        help="Use real solvers for groups mix, link and cutoff on the named approved SSH peer")
    parser.add_argument("--keep", action="store_true", help="Keep the temporary homes even after success")
    parser.add_argument("--output", type=Path, help="Parent directory for a new, unique report folder")
    opts = parser.parse_args()
    opts.mode = "solver" if opts.allow_remote_comsol and not opts.full else "replay"
    if bool(opts.ssh) != bool(opts.checkout):
        parser.error("Give both --ssh ALIAS and --checkout PATH for a remote helper")
    if opts.allow_remote_comsol is not None:
        if not opts.ssh or opts.ssh != opts.allow_remote_comsol:
            parser.error("Real solves require explicit approval for the same --ssh alias")
        if not opts.full and (opts.soak_hours is not None or opts.group in ("memory", "errors") or opts.pace is not None):
            parser.error("Faults, synthetic timing and soak are replay checks")
    if opts.full and opts.group:
        parser.error("Choose --group or --full")
    opts.pace = opts.pace if opts.pace is not None else (1 if opts.mode == "solver" else 0.05)
    if not 0.01 <= opts.pace <= 1:
        parser.error("Use --pace between 0.01 and 1")
    if opts.soak_hours is None:
        opts.soak_hours = 8 if opts.full else 0
    elif not 0 < opts.soak_hours <= 24:
        parser.error("Use --soak-hours above zero and at most 24")
    return opts


# The one host regression of a full run. It runs before the lab build, and its failure fails the run.
PROJECT = (sys.executable, "-B", "tools/builder/test.py", "run", "--full")


def command(*args):
    print("Running", *args, flush=True)
    subprocess.run(args, check=True, cwd=catalog.ROOT)


def build():
    command("cargo", "build", "--locked", "--target-dir", str(TARGET), "-p", "comsolq", "-p", "comsolq-engine",
            "-p", "comsolq-pages", "--features", "comsolq-engine/test-lab", "--bins",
            "--example", "replay", "--example", "lab_screen")


def main():
    opts = arguments()
    if opts.run or opts.build_only:
        require_caller()
    catalog.validate()
    groups = list(catalog.GROUPS) if opts.mode == "replay" else ["mix", "link", "cutoff"]
    if opts.group:
        groups = [opts.group]
    tags = [i for name in groups for i in catalog.GROUPS[name]]
    tasks = [asdict(catalog.BY_TAG[i]) | {"seconds": catalog.BY_TAG[i].seconds} for i in tags]
    if opts.build_only:
        with recorded_run(Checks, catalog.ROOT, execution=execution([], "direct"), kind="build", stage="lab") as history:
            with history.step("build", "build"):
                build()
            history.finish("passed", exitCode=0)
        return
    if not opts.run:
        print(json.dumps({"mode": opts.mode, "groups": groups, "jobs": tasks, "soakHours": opts.soak_hours,
                          "additionalSolves": bool(opts.full and opts.allow_remote_comsol)}, indent=2))
        return

    tier = "T6" if opts.full else "T5" if opts.ssh else "T4"
    mode = "replay-solver" if opts.full and opts.allow_remote_comsol else opts.mode
    with recorded_run(Checks, catalog.ROOT, execution=execution([], "direct"), stage=mode, tier=tier,
                      modules=groups, target="ssh" if opts.ssh else "local") as history:
        run_scenarios(opts, groups, tags, tasks, history)
        history.finish("passed", exitCode=0)


def run_scenarios(opts, groups, tags, tasks, history):
    parent = opts.output or catalog.ROOT / "private" / "reports"
    parent.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    report = Path(tempfile.mkdtemp(prefix=stamp + "-", dir=parent)).resolve()
    print(f"Report: {report}", flush=True)
    status = {"status": "running", "mode": opts.mode, "link": "SSH" if opts.ssh else "local",
              "groups": groups, "seed": opts.seed, "pace": opts.pace, "soakHours": opts.soak_hours,
              "completed": [], "notChecked": ["desktop appearance", "sleep and wake", "power loss",
                                            "host memory exhaustion"]}
    if not opts.ssh:
        status["notChecked"].append("physical network")
    if not opts.allow_remote_comsol:
        status["notChecked"].extend(["COMSOL numerics", "hardware GPU"])
    elif opts.mode == "solver":
        status["notChecked"].append("injected memory and failure cases")
    atomic(report / "plan.json", json.dumps(tasks, indent=2))

    def save():
        atomic(report / "status.json", json.dumps(status, indent=2))

    def step(name, action):
        status["step"] = name
        save()
        with history.step(name, "build" if name == "build" else "test"):
            action()
        status["completed"].append(name)
        save()

    def exercise(name, action, options=opts):
        folder = report / name
        folder.mkdir()
        with Lab(options, folder).open() as lab:
            action(lab)

    def workload(lab):
        for name in groups:
            lab.trace(f"Starting {name}")
            getattr(flow, name)(lab)
        result = audit.verify(lab, tags)
        status.update(states=result["states"], attempts=result["attempts"])

    try:
        if opts.full:
            step("project", lambda: command(*PROJECT))
        step("build", build)
        step("workload", lambda: exercise("workload", workload))
        if opts.full:
            opts.seed = 481 if opts.seed is None else opts.seed + 1
            status["repeatSeed"] = opts.seed

            def repeat(lab):
                flow.mix(lab)
                audit.verify(lab, catalog.GROUPS["mix"])

            step("repeat", lambda: exercise("repeat", repeat))
            step("boundaries", lambda: exercise("boundaries", extended.boundaries))
            step("cpu-load", lambda: exercise("cpu-load", extended.cpu_load))
            step("remote-memory", lambda: exercise("remote-memory", extended.remote_memory))
            step("observed-growth", lambda: exercise("observed-growth", extended.observed_growth))
        if opts.mode == "replay" and "memory" in groups:
            step("pressure", lambda: exercise("pressure", extended.pressure))
            if os.name == "nt":
                step("commit", lambda: exercise("commit", lambda lab: extended.pressure(lab, "commit-pressure")))
        if opts.full and opts.allow_remote_comsol:
            physical = copy.copy(opts)
            physical.mode, physical.pace, physical.seed = "solver", 1, None

            def solves(lab):
                flow.mix(lab)
                flow.link(lab)
                flow.cutoff(lab)
                result = audit.verify(lab, range(1, 39))
                status["solver"] = {"states": result["states"], "attempts": result["attempts"]}

            step("solver", lambda: exercise("solver", solves, physical))
        if opts.soak_hours:
            step("soak", lambda: exercise("soak", lambda lab: extended.soak(lab, opts.soak_hours)))
        if opts.full and os.name == "nt":
            step("idle", lambda: command(sys.executable, "-B", "tools/measure_engine.py"))
        status["status"] = "passed"
    except BaseException:
        status.update(status="failed", error=traceback.format_exc())
        raise
    finally:
        save()
        print(f"{status['status']}: {report}", flush=True)
