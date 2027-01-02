"""Check a running private Queen and helper with real Python jobs. Keep fetched evidence."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from threading import Barrier
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[2]
EXAMPLE = ROOT / "examples/async_optimization"
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "sdk/python"), str(EXAMPLE)]

from builder.direct import standalone
from comsol_runner import Runner, RunnerError
from fem import solve


DATA = bytes(range(256)) * 4097
PROBE = dict(inputs=["input.bin"], outputs=["reply.bin", "report.json"], cores=1, memory=1)
TIMEOUT = 90


def check(condition, detail):
    if not condition:
        raise AssertionError(detail)


def digest(data):
    return sha256(data).hexdigest()


def rejected(operation, detail):
    try:
        operation()
    except RunnerError as error:
        check(error.code == 2 and detail in str(error), error.response)
    else:
        raise AssertionError(f"Expected refusal mentioning {detail}")


class Lab:
    def __init__(self, args, project):
        self.project = project
        self.cli = args.cli.resolve(strict=True)
        self.local, self.remote = args.local, args.remote
        self.runner = Runner(self.cli, cwd=project)
        self.submitted = []

    def command(self, *args, discard=False, timeout=30):
        result = subprocess.run(
            [self.cli, *args, "--json"], cwd=self.project, stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL if discard else subprocess.PIPE,
            stderr=subprocess.PIPE, encoding="utf-8", timeout=timeout,
        )
        check(result.returncode == 0, (args, result.returncode, result.stdout, result.stderr))
        if not discard:
            return json.loads(result.stdout)

    def prepare(self, home):
        status = self.command("engine", "status")
        check(status["running"] and not status["installed"] and Path(status["home"]).samefile(home), status)
        hosts = {m["id"]: m for m in self.runner.machines()}
        check(self.local != self.remote and set(hosts) == {self.local, self.remote}, list(hosts))
        check(hosts[self.local]["address"] is None and hosts[self.remote]["address"], "Wrong local or helper ID")
        check(Path(hosts[self.local]["folder"]).resolve().is_relative_to(home), "Use private Queen storage")
        check(self.command("progress")["remaining"] == 0, "The test needs an idle queue")
        environments = self.runner.environments()
        self.platforms = {}
        for key, host in hosts.items():
            check(host["online"] and not host["paused"] and host["coreLimit"] >= 2 and host["memoryLimit"] >= 2,
                  f"{key} needs two free cores and 2 GB")
            env, = [e for e in environments[key] if e["name"] == "default"]
            check(not env.get("error") and env["version"] and env["platform"], env)
            self.platforms[key] = env["platform"]
            print(f"{key} Python {env['version']} on {env['platform']}", flush=True)
        (self.project / "AGENTS.md").touch()
        (self.project / "input.bin").write_bytes(DATA)
        shutil.copyfile(Path(__file__).with_name("probe.py"), self.project / "probe.py")
        shutil.copyfile(EXAMPLE / "fem.py", self.project / "fem.py")

    def track(self, data):
        self.submitted.extend(data["jobs"])
        check(data["id"] and data["jobs"], data)
        return data["id"]

    def completed(self, job, state="done", timeout=TIMEOUT):
        item, = self.runner.completed(job, timeout=timeout)
        check(item["id"] == job and item["state"] == state, self.runner.query(job, log=True))
        row, = self.runner.query(job)
        check(row["id"] == job and row["state"] == state, row)
        return row

    def fetch(self, job):
        destination = self.project / "results" / job
        copied = self.runner.fetch(job, destination)
        check(copied["code"] == 0 and copied["files"], copied)
        return destination / job if "." in job else destination

    def check_probe(self, job, seed, machine):
        row, = self.runner.query(job)
        check(row["machine"] == machine and row["params"]["seed_id"] == seed, row)
        folder = self.fetch(job)
        report = json.loads((folder / "report.json").read_text(encoding="utf-8"))
        check(report["platform"] == self.platforms[machine] and report["seed_id"] == seed, report)
        check(report["input"] == digest(DATA), report)
        check(report["output"] == digest(seed.encode() + DATA[::-1]) == digest((folder / "reply.bin").read_bytes()),
              report)
        print(f"{job} {machine} {seed} SHA256 in {report['input']} out {report['output']}", flush=True)
        return report

    def singles(self):
        for machine in (self.local, self.remote):
            params = dict(seed_id="single-" + machine, seconds=0)
            job = self.track(self.runner.submit("probe.py", params, machine=machine, **PROBE))
            self.completed(job)
            self.check_probe(job, params["seed_id"], machine)

    def parallel(self):
        start = Barrier(2, timeout=10)

        def client(machine):
            env = {"CLAUDE_CODE_SESSION_ID": "", "CODEX_THREAD_ID": uuid4().hex}
            runner = Runner(self.cli, cwd=self.project, env=env)
            rows = [dict(seed_id=f"{machine}-{i}", seconds=seconds) for i, seconds in enumerate((3, 10))]
            start.wait()
            submission = runner.submit_batch("probe.py", rows, machine=machine, **PROBE)
            batch = self.track(submission)
            fast, slow = submission["jobs"]
            with closing(runner.completed(batch, timeout=TIMEOUT)) as updates:
                first = next(updates)
                check((first["id"], first["state"]) == (fast, "done"), first)
                a = self.check_probe(fast, rows[0]["seed_id"], machine)
                sibling, = runner.query(slow)
                check(sibling["state"] == "running", sibling)
                print(f"{fast} fetched while {slow} was running", flush=True)
                last, = updates
                check((last["id"], last["state"]) == (slow, "done"), last)
                b = self.check_probe(slow, rows[1]["seed_id"], machine)
            # Monotonic clocks are comparable only on the same computer.
            overlap = min(a["end"], b["end"]) - max(a["start"], b["start"])
            check(overlap > 0, (a, b))
            print(f"{batch} {machine} worker overlap {overlap / 1e9:.3f} s", flush=True)
            return batch

        with ThreadPoolExecutor(max_workers=2) as pool:
            local, remote = pool.map(client, (self.local, self.remote))
        check(local != remote, (local, remote))

    def auto_replay(self):
        with closing(self.runner.watch(timeout=15)) as stream:
            snapshot = next(stream)
            check(snapshot["type"] == "snapshot", snapshot)
            cursor = snapshot["cursor"]
        job = self.track(self.runner.submit("probe.py", dict(seed_id="auto", seconds=1), **PROBE))
        row = self.completed(job)
        check(row["machine"] in self.platforms, row)
        self.check_probe(job, "auto", row["machine"])
        seen = {cursor}
        states = []
        with closing(self.runner.watch(job, cursor=cursor, timeout=15)) as stream:
            for frame in stream:
                check(frame.get("replayed") and frame["cursor"] not in seen, frame)
                seen.add(frame["cursor"])
                states.extend(j["state"] for j in frame["jobs"])
                if "done" in states:
                    break
        check("running" in states and states[-1] == "done", states)
        print(f"{job} resumed after disconnect, replayed {len(seen) - 1} events", flush=True)

    def cancel_retry(self):
        params = dict(seed_id="retry", seconds=6)
        job = self.track(self.runner.submit("probe.py", params, machine=self.remote, **PROBE))
        with closing(self.runner.watch(job, timeout=TIMEOUT)) as stream:
            for frame in stream:
                if any(j["state"] == "running" and j["percent"] == 42 for j in frame["jobs"]):
                    break
                check(not any(j["endedAt"] is not None for j in frame["jobs"]), frame)
        self.runner.cancel(job, note="Test cancellation")
        self.completed(job, "stopped")
        # A retry must use the immutable input, even after a local edit.
        (self.project / "input.bin").write_bytes(b"changed")
        try:
            replacement = self.track(self.runner.retry(job, machine=self.remote))
            check(job != replacement, replacement)
            self.completed(replacement)
            self.check_probe(replacement, params["seed_id"], self.remote)
        finally:
            (self.project / "input.bin").write_bytes(DATA)
        print(f"{job} stopped and retried as {replacement}", flush=True)
