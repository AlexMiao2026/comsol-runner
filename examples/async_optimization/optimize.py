"""Refill the queue as individual evaluations finish, with restartable proposals."""

import argparse
from collections import deque
from contextlib import closing
import hashlib
import json
import math
import os
from pathlib import Path
import uuid

from strategies import STRATEGIES, best


SCRIPT = Path(__file__).with_name("fem.py").resolve()


def save(path, state):
    temporary = path.with_suffix(".tmp")
    with temporary.open("w", encoding="utf-8") as file:
        json.dump(state, file, indent=2, allow_nan=False)
        file.flush()
        os.fsync(file.fileno())
    temporary.replace(path)


def restore(path, options):
    if path.exists():
        state = json.loads(path.read_text(encoding="utf-8"))
        if state["options"] != options:
            raise ValueError("Resume with the same settings and files or use a new --state folder.")
        return state
    names = STRATEGIES if options["strategy"] == "all" else [options["strategy"]]
    state = dict(options=options, run=uuid.uuid4().hex, history={name: [] for name in names},
                 pending={})
    save(path, state)
    return state


def submit(runner, proposal, options):
    reply = runner.submit(
        SCRIPT, proposal, request_id=proposal["seed_id"], outputs=["result.json"],
        environment=options["environment"], machine=options["machine"], cores=1,
        project="fan-noise",
    )
    if not reply["id"]:
        raise RuntimeError(f"No job ID returned for {proposal['seed_id']}.")
    return reply["id"]


def collect(runner, folder, event, proposal):
    job = event["id"]
    if event["state"] != "done":
        raise RuntimeError(f"{job} ended with state {event['state']}. Inspect comsolq show {job}.")
    destination = folder / proposal["seed_id"]
    report = runner.fetch(job, destination)
    if report["code"] != 0:
        raise RuntimeError(f"Fetch failed for {job}: {report['notes']}")
    # A grouped replacement can share its seed folder with an earlier single run.
    output = destination / job if "." in job else destination
    result = json.loads((output / "result.json").read_text(encoding="utf-8"))
    if (any(result[key] != value for key, value in proposal.items())
            or not math.isfinite(result["value"]) or not 0 <= result["residual"] <= 1e-10):
        raise ValueError(f"Invalid or mismatched FEM result from {job}.")
    return dict(result, job=job)


def optimize(runner, folder, *, budget, inflight, strategy="all", environment="default",
             machine=None, timeout=300):
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / "checkpoint.json"
    options = dict(budget=budget, inflight=inflight, strategy=strategy, environment=environment,
                   machine=machine, project_root=str(Path.cwd()),
                   model=hashlib.sha256(SCRIPT.read_bytes()).hexdigest())
    state = restore(path, options)
    history, pending = state["history"], state["pending"]
    ready = deque(name for name in history if name not in pending and len(history[name]) < budget)

    # A crash may leave a proposal with an accepted request but no local job ID.
    for item in pending.values():
        if "job" not in item:
            item["job"] = submit(runner, item["proposal"], options)
            save(path, state)

    while ready or pending:
        while ready and len(pending) < inflight:
            name = ready.popleft()
            x, y = STRATEGIES[name](history[name])
            seed = f"{state['run']}-{name}-{len(history[name]) + 1}"
            proposal = dict(seed_id=seed, x=x, y=y, n=20)
            pending[name] = dict(proposal=proposal)
            save(path, state)
            pending[name]["job"] = submit(runner, proposal, options)
            save(path, state)
            print(f"{seed} submitted as {pending[name]['job']}", flush=True)

        jobs = [item["job"] for item in pending.values()]
        with closing(runner.completed(jobs, timeout=timeout)) as events:
            event = next(events, None)
        if event is None:
            raise RuntimeError(f"No completion for {jobs}.")
        # A replacement can have a new J number. The evaluated seed stays the same.
        seeds = {item["proposal"]["seed_id"]: name for name, item in pending.items()}
        name = seeds[event["params"]["seed_id"]]
        result = collect(runner, folder, event, pending[name]["proposal"])
        history[name].append(result)
        del pending[name]
        save(path, state)
        print(f"{result['seed_id']} finished on {result['job']}: {result['value']:.9g}", flush=True)
        if len(history[name]) < budget:
            ready.append(name)

    return {name: best(rows) for name, rows in history.items()}


def main():
    from comsol_runner import Runner

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", type=Path, required=True)
    parser.add_argument("--budget", type=int, default=8, help="Evaluations per strategy")
    parser.add_argument("--inflight", type=int, choices=range(1, 4), default=3)
    parser.add_argument("--strategy", choices=["all", *STRATEGIES], default="all")
    parser.add_argument("--environment", default="default")
    parser.add_argument("--machine")
    parser.add_argument("--executable", default="comsolq")
    parser.add_argument("--timeout", type=int, default=300, help="Seconds per completion")
    args = parser.parse_args()
    if args.budget < 1 or args.timeout < 1:
        parser.error("Budget and timeout must be positive.")
    results = optimize(Runner(args.executable), args.state.resolve(), budget=args.budget,
                       inflight=args.inflight, strategy=args.strategy, environment=args.environment,
                       machine=args.machine, timeout=args.timeout)
    print(json.dumps(results, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
