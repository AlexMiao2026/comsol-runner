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
SCIENCE = {"numpy": "2.2.6", "scipy": "1.15.3", "shapely": "2.1.1",
           "scikit-image": "0.25.2", "threadpoolctl": "3.6.0"}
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
        self.storage = Path(hosts[self.local]["folder"]).resolve()
        check(self.storage.is_relative_to(home.resolve()), "Use private Queen storage")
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
        if item["id"] != job or item["state"] != state:
            raise AssertionError(self.runner.query(job, log=True))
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
        check(row["runtime"] == "python" and row["python"]["environment"] == "default", row)
        folder = self.fetch(job)
        report = json.loads((folder / "report.json").read_text(encoding="utf-8"))
        check(report["platform"] == self.platforms[machine] and report["seed_id"] == seed, report)
        check(report["cores"] == report["threads"] == str(row["cores"]) == "1", report)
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
            return slow

        with ThreadPoolExecutor(max_workers=2) as pool:
            local, remote = pool.map(client, (self.local, self.remote))
        # The Queen records both attempts on one clock.
        runs = self.runner.query([local, remote])
        check({row["machine"] for row in runs} == {self.local, self.remote}, runs)
        check(max(row["start"] for row in runs) < min(row["endedAt"] for row in runs), runs)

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
        check(self.runner.wait(job, timeout=0)["code"] == 3, job)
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

    def failures(self):
        missing = "comsolq-missing-distribution"
        before = self.command("progress")["total"]
        for machine in (self.local, self.remote):
            rejected(lambda: self.runner.submit("probe.py", dict(seed_id="missing", seconds=0),
                                                machine=machine, requires=[missing], **PROBE), missing)
        check(self.command("progress")["total"] == before, "A missing package left a job in the queue")
        params = dict(seed_id="failure", seconds=0)
        job = self.track(self.runner.submit("probe.py", params, machine=self.remote, **PROBE))
        self.completed(job, "failed")
        failure, = self.runner.query(job, log=True)
        check(self.runner.wait(job, timeout=0)["code"] == 1, job)
        check("deliberate worker failure" in "\n".join(failure["log"]), failure)
        print(f"{job} failed as expected, both computers refused a missing package", flush=True)

    def lost_reply(self):
        key = uuid4().hex
        before = self.command("progress")["total"]
        # Discard stdout at the transport boundary. --again disables ordinary job deduplication.
        self.command("submit", "probe.py", "seconds=0", "seed_id=lost", "--python", "default",
                     "--input", "input.bin", "--output", "reply.bin", "--output", "report.json",
                     "--request-id", key, "--machine", self.local, "--cores", "1", "--memory", "1",
                     "--again", discard=True)
        check(self.command("progress")["total"] == before + 1, "First request was not committed")
        options = dict(request_id=key, machine=self.local, force=True, **PROBE)
        recovered = self.runner.submit("probe.py", dict(seed_id="lost", seconds=0), **options)
        job = self.track(recovered)
        check(recovered["requestId"] == key, recovered)
        rejected(lambda: self.runner.submit("probe.py", dict(seed_id="changed", seconds=0), **options), key)
        check(self.command("progress")["total"] == before + 1, "Request replay allocated another job")
        self.completed(job)
        self.check_probe(job, "lost", self.local)
        print(f"{job} recovered after a lost reply, conflicting request refused", flush=True)

    def fem(self):
        x, y, n = 0.26, 0.61, 24
        reference = solve(x, y, n)
        peaks = []
        for machine in (self.local, self.remote):
            params = dict(seed_id="mesh-" + machine, x=x, y=y, n=n)
            job = self.track(self.runner.submit("fem.py", params, machine=machine,
                                                cores=1, memory=1, outputs=["result.json"]))
            row = self.completed(job)
            check(row["machine"] == machine, row)
            result = json.loads((self.fetch(job) / "result.json").read_text(encoding="utf-8"))
            check(all(result[k] == v for k, v in params.items()), result)
            check(0 <= result["residual"] <= 1e-10 and result["value"] > 0, result)
            check(math.isclose(result["value"], reference["value"], rel_tol=1e-10), result)
            peaks.append(result["value"])
            print(f"{job} {machine} FEM peak {result['value']:.12g} residual {result['residual']:.3g}", flush=True)
        check(math.isclose(*peaks, rel_tol=1e-10), peaks)

    def science(self):
        import numpy as np
        import shapely

        for machine, environments in self.runner.environments().items():
            env, = [entry for entry in environments if entry["name"] == "default"]
            installed = {name: env["packages"].get(name) for name in SCIENCE}
            check(installed == SCIENCE, (machine, installed))
        for name in ("science.py", "field_ops.py"):
            shutil.copyfile(Path(__file__).with_name(name), self.project / name)
        field = np.arange(120, dtype=float).reshape(10, 12)
        np.save(self.project / "field.npy", field, allow_pickle=False)
        np.savez_compressed(self.project / "calibration.npz", matrix=[[3., 1.], [1., 2.]])
        (self.project / "targets.csv").write_text("7,4\n", encoding="utf-8")
        (self.project / "settings.json").write_text('{"scale": 0.25}', encoding="utf-8")
        (self.project / "boundary.wkb").write_bytes(shapely.box(2.5, 1.5, 8.5, 6.5).wkb)
        inputs = ["field_ops.py", "field.npy", "calibration.npz", "targets.csv", "settings.json", "boundary.wkb"]
        codes = self.command("machine")["machineCodes"]
        submission = self.command(
            "submit", "science.py", "seed_id=0007", "--project", "fan-noise", "--project-code", "FN",
            "--new-round", "--task-key", "calibration", "--set-key", "rectangle",
            "--machines", f"{self.local},{self.remote}", "--python", "default", "--requires", ",".join(SCIENCE),
            *(word for name in inputs for word in ("--input", name)),
            "--output", "calibrated.npy", "--output", "science.json", "--cores", "1", "--memory", "2",
        )["data"]
        batch = self.track(submission)
        check(len(submission["jobs"]) == 2, submission)
        for item in self.runner.completed(batch, timeout=TIMEOUT):
            if item["state"] != "done":
                raise AssertionError(self.runner.query(item["id"], log=True))
        rows = self.runner.query(batch)
        check({row["machine"] for row in rows} == {self.local, self.remote}, rows)
        experiment, = {row["experiment"]["id"] for row in rows}
        # The calibration has the exact solution (2, 1). Integer sample centers exclude the half-cell border.
        expected = np.zeros_like(field)
        expected[2:7, 3:9] = 0.25 * (2 * field[2:7, 3:9] + 1)
        images = []
        for row in rows:
            job, machine, label = row["id"], row["machine"], row["experiment"]
            check((label["taskKey"], label["parameterKey"]) == ("calibration", "rectangle"), row)
            check(row["displayId"] == f"{experiment}-{codes[machine]}", row)
            check(row["cpuSeconds"] > 0 and row["peakMemory"] > 0, row)
            folder = self.fetch(job)
            sidecar = json.loads((folder / "experiment.json").read_bytes())
            check(sidecar["id"] == job and sidecar["experiment"] == label, sidecar)
            report = json.loads((folder / "science.json").read_bytes())
            check(report["versions"] == SCIENCE and report["platform"] == self.platforms[machine], report)
            check(report["seed_id"] == "0007" and report["pixels"] == 30, report)
            check(math.isclose(report["mean"], expected[2:7, 3:9].mean(), rel_tol=1e-12), report)
            check(all(threads == 1 for _, threads in report["pools"]), report)
            image = np.load(folder / "calibrated.npy", allow_pickle=False)
            np.testing.assert_allclose(image, expected, rtol=1e-12, atol=0)
            images.append(image)
            print(f"{job} {machine} {row['displayId']} CPU {row['cpuSeconds']:.4f} s, "
                  f"peak {row['peakMemory']:.4f} GB, libraries {report['versions']}, pools {report['pools']}",
                  flush=True)
        np.testing.assert_allclose(*images, rtol=1e-12, atol=0)

    def mixed(self):
        local = self.command("machine", self.local)
        check(local["address"] is None and Path(local["folder"]).resolve() == self.storage,
              "The local Queen or its private job directory changed")
        check(local["comsol"] and "COMSOLQ_REPLAY" not in os.environ, "Expected local COMSOL")
        shutil.copyfile(ROOT / "docs/agents/TipSweep.java", self.project / "TipSweep.java")
        java = self.track(self.command("submit", "TipSweep.java", "--machine", self.local,
                                       "--cores", "2", "--gpu", "off", "--again", timeout=180)["data"])
        params = dict(seed_id="mixed", seconds=1)
        python = self.track(self.runner.submit("probe.py", params, machine=self.local, **PROBE))
        active = {row["id"] for row in self.runner.queue()["jobs"] if row["endedAt"] is None}
        check({java, python} <= active, f"Expected {java} and {python} together in the queue")
        rows = list(self.runner.completed([java, python], timeout=360))
        check({r["id"] for r in rows if r["state"] == "done"} == {java, python}, rows)
        model, = self.runner.query(java)
        check(model["machine"] == self.local and model["runtime"] == "comsol", model)
        check(Path(model["folder"]).resolve() == self.storage / java, model["folder"])
        folder = self.fetch(java)
        check((folder / "tip.csv").stat().st_size and (folder / "field.png").read_bytes().startswith(b"\x89PNG"),
              f"Missing COMSOL results for {java}")
        self.check_probe(python, "mixed", self.local)
        print(f"Mixed local queue completed {java} and {python}", flush=True)

    def stop_pending(self):
        if not self.submitted:
            return
        active = {row["id"]: row for row in self.runner.queue()["jobs"] if row["endedAt"] is None}
        pending = set(self.submitted).intersection(active)
        for job in pending:
            if active[job]["state"] != "stopping":
                self.command("stop", job, "--kill")
        if pending:
            ended = list(self.runner.completed(sorted(pending), timeout=30))
            check({row["id"] for row in ended} == pending, ended)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--cli", type=Path, required=True, help="Path to the test comsolq executable")
    parser.add_argument("--root", type=Path, required=True, help="Scratch parent outside COMSOLQ_HOME")
    parser.add_argument("--local", required=True, help="Queen computer ID")
    parser.add_argument("--remote", required=True, help="Connected helper computer ID")
    parser.add_argument("--science", action="store_true",
                        help="Check paired scientific jobs using the prepared client and worker environments")
    parser.add_argument("--with-local-comsol", action="store_true",
                        help="Also submit a real CPU solve with TipSweep.java to the Queen computer only")
    args = parser.parse_args()
    with standalone("python-jobs"):
        home = Path(os.environ["COMSOLQ_HOME"])
        check(home.is_absolute() and home.is_dir() and home.resolve() != (Path.home() / ".comsol-runner").resolve(),
              "Set COMSOLQ_HOME to a running private Queen")
        root = args.root.resolve()
        check(not root.is_relative_to(home.resolve()), "Keep test projects outside COMSOLQ_HOME")
        root.mkdir(parents=True, exist_ok=True)
        project = Path(tempfile.mkdtemp(prefix="py-", dir=root)) / "fan-noise"
        project.mkdir()
        print(f"Python job evidence in {project}", flush=True)
        lab = Lab(args, project)
        lab.prepare(home)
        try:
            lab.singles()
            lab.parallel()
            lab.auto_replay()
            lab.cancel_retry()
            lab.failures()
            lab.lost_reply()
            lab.fem()
            if args.science:
                lab.science()
            if args.with_local_comsol:
                lab.mixed()
            check(lab.command("progress")["remaining"] == 0, "Unexpected work remains")
        except BaseException:
            lab.stop_pending()
            raise
        print(f"Verified {len(lab.submitted)} runs, local COMSOL {'included' if args.with_local_comsol else 'skipped'}")


if __name__ == "__main__":
    main()
