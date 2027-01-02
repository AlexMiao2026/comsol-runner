"""Level 2. Check the CLI and two engines after changes to helper jobs or transfers.

Build with cargo build and cargo build -p comsolq-engine --example replay, then run
py -3 tools/check_bridge.py (Mac: python3 tools/check_bridge.py). Allow about 20 seconds.
Only private copies, local sockets and temporary job folders are used.
"""

import hashlib
import json
import shlex
import sqlite3
import subprocess
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from pathlib import Path
from threading import Barrier
from typing import NamedTuple

from check_clients import private_env, private_programs
from check_jobs import CPU, SCRIPT
from scenarios.node import Node
from scenarios.remote import bridge_command
from scratch import scratch

SLOW = b"//REPLAY slow\n" + SCRIPT
ATTEMPT = "SELECT id,pid,pid_started_at,heard FROM attempt WHERE job_id=?"


class Attempt(NamedTuple):
    identity: tuple
    cursor: int
    folder: Path


class BridgeFolders(unittest.TestCase):
    def test_only_private_mac_folders_can_form_a_bridge_command(self):
        for parent in ("/Volumes/APFS/0_tmp/testing", "/Users/test/Code/0_tmp/testing"):
            root = f"{parent}/comsol-runner/cq48-a1_b2_c3"
            self.assertEqual(shlex.split(bridge_command(root)),
                             ["env", f"COMSOLQ_HOME={root}/h", f"{root}/comsolq", "bridge"])
            for invalid in (root + "/..", root + ";exit", root.replace("cq48-", "other-"),
                            root.replace("comsol-runner", "other")):
                with self.assertRaises(AssertionError):
                    bridge_command(invalid)

    def test_helper_cannot_remove_the_queues_folder(self):
        with scratch("comsol-runner", "cq48-") as folder:
            helper = Node("h", "replay", parent=Path(folder))
            with self.assertRaisesRegex(AssertionError, "Not the original"):
                helper.clean()
            self.assertTrue(helper.home.is_dir())


class Bridge(unittest.TestCase):
    def setUp(self):
        temp = scratch("comsol-runner", "cq-")
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve(strict=True)
        self.queue, self.helper = root / "q", root / "h"
        self.cli, self.engine, replay = private_programs(root)

        self.env, self.project = {}, {}
        for home in (self.queue, self.helper):
            home.mkdir()
            project = root / f"project-{home.name}" / "fan-noise"
            project.mkdir(parents=True)
            (project / "AGENTS.md").touch()
            self.project[home] = project
            self.env[home] = private_env(root, home, replay)
        # Only the queue has a route to the helper.
        self.env[self.queue]["COMSOLQ_REPLAY_HELPERS"] = json.dumps({"lab": str(self.helper)})

    def query(self, sql, *args):
        uri = (self.queue / "runner.db").as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            return db.execute(sql, args).fetchall()

    def command(self, home, *args):
        return subprocess.run([self.cli, *args, "--json"], env=self.env[home], cwd=self.project[home],
                              capture_output=True, stdin=subprocess.DEVNULL, encoding="utf-8", timeout=25)

    def ask(self, home, *args, code=0):
        done = self.command(home, *args)
        self.assertEqual(done.returncode, code, f"{home.name} {args}: {done.stdout} {done.stderr}")
        return json.loads(done.stdout)

    def ready(self, home, engine):
        deadline = time.monotonic() + 12
        while True:
            self.assertIsNone(engine.poll(), f"{home.name} exited during startup")
            if home == self.helper:
                lines = self.ask(home, "engine", "log")["lines"]
                if any("Helper started." in line for line in lines):
                    self.assertTrue(json.loads((home / "helper.json").read_bytes())["replay"])
                    return
            else:
                done = self.command(home, "engine")
                if done.returncode != 5:
                    self.assertEqual(done.returncode, 0, done.stdout)
                    self.assertEqual(Path(json.loads(done.stdout)["home"]), home)
                    self.assertEqual(self.query("SELECT value FROM setting WHERE name='replay'"), [("1",)])
                    return
            self.assertLess(time.monotonic(), deadline, f"{home.name} failed to start")

    @contextmanager
    def running(self, home, *, stopped=False):
        helper = home == self.helper
        args = [self.engine, "--helper"] if helper else [self.engine]
        with subprocess.Popen(args, env=self.env[home], cwd=home, stdin=subprocess.DEVNULL) as engine:
            try:
                self.ready(home, engine)
                yield
                if stopped:
                    self.assertEqual(engine.wait(timeout=10), 0)
                else:
                    self.assertIsNone(engine.poll(), f"{home.name} exited unexpectedly")
            except Exception:
                log = home / "engine.log"
                if log.exists():
                    print(log.read_text("utf-8"))
                if not helper and engine.poll() is None and (home / "runner.db").is_file():
                    active = self.query("SELECT id FROM job WHERE ended_at IS NULL")
                    if active:
                        self.command(home, "stop", *(job for job, in active), "--any", "--kill")
                        self.command(home, "wait", *(job for job, in active), "--for", "8s")
                raise
            finally:
                try:
                    if engine.poll() is None:
                        self.ask(home, "engine", "stop")
                        self.assertEqual(engine.wait(timeout=10), 0)
                finally:
                    if engine.poll() is None:
                        engine.kill()
                        engine.wait(timeout=5)

    def connected(self):
        deadline = time.monotonic() + 15
        while not self.ask(self.queue, "machine", "Lab")["online"]:
            self.assertLess(time.monotonic(), deadline, "Lab stayed offline")
        status = self.ask(self.helper, "engine")
        self.assertEqual(Path(status["home"]), self.helper)
        self.assertEqual(len(status["machines"]), 2)
        self.assertTrue(all(m["online"] for m in status["machines"]))
        self.assertFalse((self.helper / "runner.db").exists())

    def helper_state(self, expected):
        deadline = time.monotonic() + 20
        while True:
            machine = self.ask(self.queue, "machine", "Lab")
            if machine.get("helper") == expected:
                return machine
            self.assertLess(time.monotonic(), deadline, machine)

    def test_watch_reconnects_and_recovers_both_edges_of_a_pause(self):
        home = self.helper
        (self.project[self.queue] / "TipSweep.java").write_bytes(SCRIPT)
        with self.running(self.queue), ThreadPoolExecutor(max_workers=1) as reader:
            self.ask(self.queue, "pause")
            self.ask(self.queue, "submit", "TipSweep.java", *CPU)
            with subprocess.Popen(
                [self.cli, "watch", "--reconnect", "--json"], env=self.env[home], cwd=self.project[home],
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, encoding="utf-8"
            ) as watch:
                def receive():
                    return json.loads(reader.submit(watch.stdout.readline).result(timeout=15))

                try:
                    with self.running(home):
                        self.ask(self.queue, "machine", "add", "Lab", "--ssh", "lab")
                        self.connected()
                        first = receive()
                        self.assertEqual(first["type"], "snapshot")
                        self.assertFalse(first["jobs"][0]["paused"])
                    # No client is connected. The final status alone would lose both changes.
                    self.ask(self.queue, "pause", "J1")
                    self.ask(self.queue, "resume", "J1")
                    with self.running(home):
                        self.connected()
                        paused, resumed = receive(), receive()
                        self.assertEqual([e["jobs"][0]["paused"] for e in (paused, resumed)], [True, False])
                        self.assertEqual([e["progress"]["paused"] for e in (paused, resumed)], [1, 0])
                        self.assertTrue(paused["replayed"] and resumed["replayed"])
                        self.ask(self.queue, "pause", "J1")
                        live = receive()
                        self.assertTrue(live["jobs"][0]["paused"])
                        self.assertNotIn("replayed", live)
                        self.assertEqual(len({e["cursor"] for e in (first, paused, resumed, live)}), 4)
                finally:
                    watch.terminate()

    def test_concurrent_submissions(self):
        with self.running(self.helper), self.running(self.queue):
            self.ask(self.queue, "machine", "add", "Lab", "--ssh", "lab")
            self.connected()
            self.ask(self.queue, "pause")
            for home in (self.queue, self.helper):
                (self.project[home] / "TipSweep.java").write_bytes(SCRIPT)

            start = Barrier(33, timeout=15)

            def submit(i):
                home = self.helper if i % 2 == 0 else self.queue
                start.wait()
                report = self.ask(home, "submit", "TipSweep.java", f"length={60 + i}[mm]", *CPU)
                job, = report["data"]["jobs"]
                return job

            with ThreadPoolExecutor(max_workers=start.parties) as clients:
                jobs = list(clients.map(submit, range(start.parties)))
            self.assertEqual(len(set(jobs)), start.parties)
            for home in (self.queue, self.helper):
                listed = self.ask(home, "list")["jobs"]
                self.assertCountEqual([j["id"] for j in listed], jobs)
                self.assertTrue(all(j["state"] == "waiting" for j in listed))
                page = self.ask(home, "timeline", "--slots")
                self.assertCountEqual([row["id"] for row in page["rows"]], jobs)
            self.assertEqual(self.query("SELECT id FROM attempt"), [])

    def test_paired_experiment_submitted_and_fetched_on_helper(self):
        with self.running(self.helper), self.running(self.queue):
            local, = self.ask(self.queue, "machine")["machines"]
            self.ask(self.queue, "machine", "add", "Lab", "--ssh", "lab")
            self.connected()
            self.ask(self.queue, "machine", local["id"], "--code", "Q1")
            self.ask(self.queue, "machine", "Lab", "--code", "L2")
            self.ask(self.queue, "project", "register", "--code", "fn", "--name", "fan-noise")
            self.ask(self.queue, "pause")
            for project in self.project.values():
                (project / "TipSweep.java").write_bytes(SCRIPT)
            pair = ("submit", "TipSweep.java", "--experiment", "FN8.1.1", "--machines",
                    f"{local['id']},lab", *CPU)
            members = ["J1.1", "J1.2"]
            preview = self.ask(self.helper, *pair, "--dry-run")["data"]
            self.assertEqual(preview["jobs"], members)
            self.assertEqual(self.query("SELECT id FROM experiment"), [])
            self.assertEqual(self.ask(self.helper, *pair)["data"]["jobs"], members)
            repeated = self.ask(self.queue, *pair)["data"]
            self.assertEqual((repeated["jobs"], repeated["duplicates"]), ([], members))
            waiting = self.ask(self.queue, "list", "--experiment", "FN8")["jobs"]
            self.assertCountEqual([job["id"] for job in waiting], members)
            for job in waiting:
                self.assertEqual(job["experiment"]["displayId"], "FN8.1.1")
                self.assertIsNone(job["experiment"]["machineCode"])
            self.ask(self.queue, "resume")
            self.ask(self.helper, "wait", "J1", "--for", "18s")
            self.ask(self.helper, "fetch", "J1", "--to", "paired")
            jobs = self.ask(self.queue, "show", "FN8.1.1")["data"]["jobs"]
            self.assertCountEqual([j["id"] for j in jobs], members)
            expected = {local["id"]: "FN8.1.1-Q1", "lab": "FN8.1.1-L2"}
            self.assertCountEqual([j["machine"] for j in jobs], expected)
            for job in jobs:
                display = expected[job["machine"]]
                self.assertEqual((job["state"], job["displayId"]), ("done", display))
                match, = self.ask(self.helper, "show", display)["data"]["jobs"]
                self.assertEqual(match["id"], job["id"])
                folder = self.project[self.helper] / "paired" / job["id"]
                sidecar = json.loads((folder / "experiment.json").read_bytes())
                self.assertEqual((sidecar["id"], sidecar["displayId"]), (job["id"], display))
                self.assertEqual(sidecar["experiment"]["id"], "FN8.1.1")
                original = self.queue / "jobs/J1/results" / job["id"] / "tip.csv"
                self.assertEqual((folder / "tip.csv").read_bytes(), original.read_bytes())
            self.assertEqual(self.query("PRAGMA foreign_key_check"), [])

    def test_helper_lifecycle(self):
        stop = ("machine", "Lab", "--stop-helper")
        reconnect = ("machine", "Lab", "--reconnect")
        with self.running(self.helper, stopped=True), self.running(self.queue):
            self.ask(self.queue, "machine", "add", "Lab", "--ssh", "lab")
            self.connected()
            self.ask(self.helper, *stop, code=2)
            self.ask(self.queue, *stop, "--as", "agent", code=2)
            self.ask(self.queue, *stop, "--reconnect", code=2)
            self.ask(self.queue, *stop, "--pause", code=2)
            self.assertTrue(self.ask(self.queue, *stop, "--dry-run")["dryRun"])
            self.assertTrue(self.helper_state(None)["online"])
            self.submit_remote("J1", 60)
            attempt = self.remote_running("J1")
            self.ask(self.queue, *stop)
            self.assertTrue(self.helper_state("draining")["online"])
            self.ask(self.queue, *reconnect)
            self.assertTrue(self.helper_state(None)["online"])
            self.ask(self.queue, *stop)
            self.ask(self.queue, "machine", "Lab", "--pause")
            self.ask(self.queue, "machine", "Lab", "--resume")
            self.assertFalse(self.helper_state("draining")["paused"])
            self.ask(self.queue, "machine", "Lab", "--pause")
            self.ask(self.queue, "wait", "J1", "--for", "18s")
            self.assertFalse(self.helper_state("stopped")["online"])
            self.released("J1", attempt)
            self.fetch(self.queue, "J1")
        with self.running(self.queue):
            self.assertTrue(self.helper_state("stopped")["paused"])
            self.assertTrue(self.ask(self.queue, *reconnect, "--dry-run")["dryRun"])
            pin = self.helper / "helper.json"
            original = pin.read_bytes()
            pin.write_text(json.dumps({**json.loads(original), "id": "a" * 32}), encoding="utf-8")
            try:
                self.ask(self.queue, *reconnect)
                self.assertFalse(self.helper_state("failed")["online"])
                lines = self.ask(self.helper, "engine", "log")["lines"]
                self.assertEqual(sum("Helper started." in line for line in lines), 1)
            finally:
                pin.write_bytes(original)
            try:
                self.env[self.queue]["WT_SESSION"] = "test"
                self.ask(self.queue, *reconnect, "--as", "owner")
                self.connected()
                self.assertTrue(self.helper_state(None)["paused"])
                self.assertEqual(self.query("SELECT id FROM attempt"), [(1,)])
                self.ask(self.queue, *stop)
                self.helper_state("stopped")
                self.ask(self.queue, "machine", "remove", "Lab")
                self.assertFalse(self.query("SELECT * FROM setting WHERE name='lifecycle:lab'"))
            finally:
                self.ask(self.helper, "engine", "stop")
        self.assertFalse((self.helper / "runner.db").exists())

    def test_bridge(self):
        with ThreadPoolExecutor(max_workers=1) as client, self.running(self.helper):
            self.ask(self.helper, "list", code=5)
            with self.running(self.queue):
                local, = self.ask(self.queue, "machine")["machines"]
                self.ask(self.queue, "machine", "add", "Lab", "--ssh", "lab")
                self.connected()
                self.ask(self.helper, "pause")
                self.assertTrue(self.ask(self.queue, "list")["paused"])
                self.ask(self.queue, "resume")
                self.assertFalse(self.ask(self.helper, "list")["paused"])
                self.submit_remote("J1", 60)
                watch = client.submit(self.ask, self.helper, "wait", "J1", "--for", "22s")
                attempt = self.remote_running("J1")
                live, = self.ask(self.queue, "show", "J1", "--log")["data"]["jobs"]
                self.assertEqual(live["state"], "running")
                self.assertTrue(any("payload bytes acknowledged" in event for event in live["events"]), live["events"])
                self.assertIn("batch.log", live["log"])
                self.assertTrue(any("Matrix factorization" in line for line in live["log"]))

            with self.subTest(check="while disconnected"):
                self.ask(self.helper, "list", code=5)
                self.assertFalse(watch.done(), "The helper's wait ended during the outage")
                self.assertFalse((attempt.folder / "receipt.json").exists())
            with self.running(self.queue):
                self.connected()
                self.finish_remote(attempt)
                result, = watch.result(timeout=18)["data"]["jobs"]
                self.assertEqual((result["id"], result["state"]), ("J1", "done"))
                self.submit_back(local["id"])
                self.stop_remote()
                self.assertEqual(self.query("PRAGMA foreign_key_check"), [])
        self.assertFalse((self.helper / "runner.db").exists())

    def submit_remote(self, job, length):
        (self.project[self.queue] / "TipSweep.java").write_bytes(SLOW)
        report = self.ask(self.queue, "submit", "TipSweep.java", f"length={length}[mm]", "--machine", "Lab", *CPU)
        self.assertEqual(report["data"]["jobs"], [job])

    def remote_running(self, name):
        deadline = time.monotonic() + 15
        while True:
            self.ask(self.queue, "wait", name, "--for", "1s", code=4)
            job, = self.ask(self.queue, "show", name)["data"]["jobs"]
            if job["stage"] == "run":
                break
            self.assertLess(time.monotonic(), deadline, job)
        self.assertEqual(job["state"], "running")
        row, = self.query(ATTEMPT, name)
        self.assertTrue(all(row))
        order, = (self.helper / "jobs/.remote").glob("*/order.json")
        self.assertEqual((order.parent / name / "original/TipSweep.java").read_bytes(), SLOW)
        return Attempt(row[:3], row[3], order.parent)

    def finish_remote(self, attempt):
        self.ask(self.queue, "wait", "J1", "--for", "18s")
        job, = self.ask(self.helper, "show", "J1", "--log")["data"]["jobs"]
        self.assertEqual(job["state"], "done")
        self.assertEqual(job["log"].count("ALL DONE"), 1, job["log"])
        self.fetch(self.queue, "J1")
        self.released("J1", attempt)

    def stop_remote(self):
        self.submit_remote("J3", 70)
        attempt = self.remote_running("J3")
        self.ask(self.queue, "stop", "J3", "--note", "Change the length")
        self.ask(self.helper, "wait", "J3", "--for", "12s", code=3)
        job, = self.ask(self.queue, "show", "J3", "--log")["data"]["jobs"]
        self.assertEqual((job["state"], job["note"]), ("stopped", "Change the length"))
        self.assertIn("Stopped.", job["log"])
        self.ask(self.queue, "fetch", "J3", "model", "--to", "stopped", code=3)
        partial = (self.project[self.queue] / "stopped/partial.mph").read_bytes()
        self.assertIn(b"length=70[mm]", partial)
        self.released("J3", attempt)

    def released(self, job, attempt):
        row, = self.query(ATTEMPT, job)
        self.assertEqual(row[:3], attempt.identity)
        heard = row[3]
        self.assertGreater(heard, attempt.cursor)
        # The terminal transaction precedes a separate, acknowledged release on the helper.
        deadline = time.monotonic() + 10
        while self.query("SELECT attempt_id FROM run_control"):
            self.assertLess(time.monotonic(), deadline, "The helper did not acknowledge cleanup")
            self.ask(self.queue, "engine")
        self.assertEqual(json.loads((attempt.folder / "receipt.json").read_bytes()), heard)
        self.assertEqual([p.name for p in attempt.folder.rglob("*") if p.is_file()], ["receipt.json"])

    def submit_back(self, local):
        project = self.project[self.helper]
        script = b"//RUN in load.csv\n" + SCRIPT
        data = b"50,0.001\n" * 100_000  # More than one transfer chunk.
        (project / "TipSweep.java").write_bytes(script)
        (project / "load.csv").write_bytes(data)
        submit = ("submit", "TipSweep.java", "--machine", local, *CPU)
        self.assertTrue(self.ask(self.helper, *submit, "--dry-run")["data"]["dryRun"])
        self.assertEqual(self.query("SELECT id FROM submission"), [(1,)])
        self.assertEqual(self.ask(self.helper, *submit)["data"]["jobs"], ["J2"])
        self.ask(self.helper, "wait", "J2", "--for", "15s")
        original = self.queue / "jobs/J2/original"
        self.assertEqual((original / "TipSweep.java").read_bytes(), script)
        self.assertEqual(hashlib.sha256((original / "load.csv").read_bytes()).digest(), hashlib.sha256(data).digest())
        self.assertEqual(self.query("SELECT s.machine_id,a.machine_id FROM submission s "
                                    "JOIN job j ON j.submission_id=s.id JOIN attempt a ON a.job_id=j.id ORDER BY s.id"),
                         [(local, "lab"), ("lab", local)])
        for home, job in [(self.queue, "J1"), (self.helper, "J2")]:
            self.assertEqual([j["id"] for j in self.ask(home, "list", "--mine")["jobs"]], [job])
        self.ask(self.helper, "fetch", "J1", "--to", "denied", code=2)
        self.assertFalse((project / "denied").exists())
        self.fetch(self.helper, "J2")

    def fetch(self, home, job):
        destination = self.project[home] / "results"
        fetch = ("fetch", job, "--to", "results")
        self.ask(home, *fetch, "--dry-run")
        self.assertFalse(destination.exists())
        destination.mkdir()
        (destination / "tip.csv").write_bytes(b"keep")
        self.ask(home, *fetch, code=2)
        self.assertEqual((destination / "tip.csv").read_bytes(), b"keep")
        self.assertFalse((destination / "field.png").exists())
        query = "SELECT count(fetched_at) FROM file WHERE category='results' AND job_id=?"
        self.assertEqual(self.query(query, job), [(0,)])
        self.ask(home, *fetch, "--replace")
        self.assertEqual(self.query(query, job), [(2,)])
        hashes = dict(self.query("SELECT path,sha256 FROM file WHERE category='results' AND job_id=?", job))
        self.assertEqual(set(hashes), {"tip.csv", "field.png"})
        for name, expected in hashes.items():
            data = (destination / name).read_bytes()
            self.assertEqual(data, (self.queue / "jobs" / job / "results" / name).read_bytes())
            self.assertEqual(hashlib.sha256(data).hexdigest(), expected)


if __name__ == "__main__":
    from builder.direct import suite
    suite("bridge", verbosity=2)
