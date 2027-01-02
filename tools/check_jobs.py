"""Level 2. Exercise the CLI, engine, database and files together in disposable replay queues.

After changes to jobs, build with cargo build and cargo build -p comsolq-engine --example replay.
Run py -3 tools/check_jobs.py (Mac: python3 tools/check_jobs.py). Allow about 35 seconds,
local processes and a temporary copy of the debug programs. No COMSOL installation is needed.
"""

import csv
import hashlib
import json
import sqlite3
import subprocess
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from pathlib import Path
from threading import Barrier

from check_clients import ROOT, private_env, private_programs
from scratch import scratch

SCRIPT = (ROOT / "docs/agents/TipSweep.java").read_bytes()
CPU = ("--cores", "1", "--memory", "2", "--gpu", "off")


class Jobs(unittest.TestCase):
    def setUp(self):
        temp = scratch("comsol-runner", "cq-")
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve(strict=True)
        self.home = root / "q"
        self.home.mkdir()
        self.project = root / "first" / "fan-noise"
        self.other = root / "second" / "fan-noise"
        for folder in (self.project, self.other):
            folder.mkdir(parents=True)
            (folder / "AGENTS.md").touch()
            (folder / "TipSweep.java").write_bytes(SCRIPT)

        self.cli, self.engine, replay = private_programs(root)
        self.env = private_env(root, self.home, replay)

    def query(self, sql, *args):
        uri = (self.home / "runner.db").as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            return db.execute(sql, args).fetchall()

    def command(self, *args, cwd=None):
        return subprocess.run([self.cli, *map(str, args), "--json"], cwd=cwd or self.project, env=self.env,
                              stdin=subprocess.DEVNULL, capture_output=True, encoding="utf-8", timeout=25)

    def ask(self, *args, code=0, cwd=None):
        reply = self.command(*args, cwd=cwd)
        self.assertEqual(reply.returncode, code, f"{args}: {reply.stdout} {reply.stderr}")
        return json.loads(reply.stdout)

    @contextmanager
    def running(self):
        # Keep a process handle so a restart waits for the actual exit, including the database lock.
        with subprocess.Popen([self.engine], env=self.env, cwd=self.home, stdin=subprocess.DEVNULL) as engine:
            verified = False
            try:
                deadline = time.monotonic() + 10
                while True:
                    hello = self.command("engine")
                    if hello.returncode != 5 or engine.poll() is not None or time.monotonic() >= deadline:
                        break
                self.assertEqual(hello.returncode, 0, hello.stdout)
                self.assertEqual(Path(json.loads(hello.stdout)["home"]), self.home)
                self.assertEqual(self.query("SELECT value FROM setting WHERE name='replay'"), [("1",)])
                self.assertEqual(self.query("SELECT job_folder FROM machine"), [(str(self.home / "jobs"),)])
                verified = True
                yield
                self.ask("engine", "stop")
                self.assertEqual(engine.wait(timeout=10), 0)
            except Exception:
                log = self.home / "engine.log"
                if log.exists():
                    print(log.read_text("utf-8"))
                if verified and engine.poll() is None:
                    active = self.query("SELECT id FROM job WHERE ended_at IS NULL")
                    self.command("stop", "--mine", "--kill")
                    if active:
                        self.command("wait", *(job for job, in active), "--for", "6s")
                raise
            finally:
                if engine.poll() is None:
                    engine.kill()

    def show(self, job):
        item, = self.ask("show", job, "--log")["data"]["jobs"]
        self.assertEqual(item["id"], job)
        return item

    def manifest(self, job):
        # The database commits before a worker replaces job.json. Wait for its acknowledgement.
        deadline = time.monotonic() + 5
        while self.query("SELECT name FROM setting WHERE name=?", f"manifest:{job[1:]}"):
            self.assertLess(time.monotonic(), deadline, f"{job} still has an unsaved manifest")
            self.ask("engine")
        data = json.loads((self.home / "jobs" / job / "job.json").read_text("utf-8"))
        self.assertEqual(data["id"], job)
        return data

    def test_watch_resumes_from_a_saved_cursor_across_app_and_queue_restarts(self):
        @contextmanager
        def watching(*args):
            with ThreadPoolExecutor(max_workers=1) as reader, subprocess.Popen(
                [self.cli, "watch", "--json", *args], env=self.env, cwd=self.project, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, encoding="utf-8"
            ) as watch:
                try:
                    yield lambda: json.loads(reader.submit(watch.stdout.readline).result(timeout=10))
                finally:
                    watch.terminate()

        self.ask("watch", "--after", "bad", code=2)
        self.ask("watch", code=5)
        scope = ("--project", "fan-noise")
        with self.running():
            self.ask("watch", "--reconnect", *scope, code=2)
            self.ask("pause")
            self.ask("submit", "TipSweep.java", *CPU)
            with watching("--reconnect", *scope) as receive:
                cursor = receive()["cursor"]
            self.ask("submit", "TipSweep.java", "--project", "snap-clip", *CPU)
            self.ask("pause", "J1")
            self.ask("resume", "J1")
        with self.running():
            with watching("--after", cursor, *scope) as receive:
                paused, resumed, restart = receive(), receive(), receive()
                self.assertEqual([e["jobs"][0]["paused"] for e in (paused, resumed)], [True, False])
                self.assertTrue(all(e["replayed"] for e in (paused, resumed, restart)))
                self.assertEqual((restart["type"], restart["reset"]), ("snapshot", "engineRestart"))
                self.assertEqual([j["id"] for j in restart["jobs"]], ["J1"])
                self.ask("pause", "J1")
                live = receive()
                self.assertNotIn("replayed", live)
                self.assertEqual(live["progress"]["paused"], 1)
            with watching("--after", "0" * 32) as receive:
                reset = receive()
                self.assertEqual((reset["type"], reset["reset"]), ("snapshot", "cursorUnavailable"))
                self.assertEqual(reset["progress"]["total"], 2)

    def test_progress_and_live_job_changes(self):
        with self.running():
            self.assertIsNone(self.ask("progress")["percent"])
            self.assertEqual(self.ask("progress", "--all-projects", "--eta"), [])
            self.assertEqual(self.ask("progress", "--eta")["etaStatus"], "empty")
            self.ask("progress", "--project", "fan-noise", code=2)
            self.ask("progress", "--batch", "J99", code=2)
            self.ask("progress", "--batch", "J1", "--all-projects", code=2)
            self.ask("pause")
            with ThreadPoolExecutor(max_workers=1) as reader, subprocess.Popen(
                [self.cli, "watch", "--json"], env=self.env, cwd=self.project, stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE, encoding="utf-8"
            ) as watch:
                def receive():
                    return json.loads(reader.submit(watch.stdout.readline).result(timeout=8))

                try:
                    first = receive()
                    self.assertEqual((first["type"], first["jobs"], first["progress"]["total"]), ("snapshot", [], 0))
                    self.ask("submit", "TipSweep.java", "--each", "length=60[mm],70[mm]", *CPU)
                    added = receive()
                    self.assertEqual(added["type"], "update")
                    self.assertCountEqual([j["id"] for j in added["jobs"]], ["J1.1", "J1.2"])
                    self.assertEqual(added["progress"]["waiting"], 2)
                    self.ask("pause", "J1.2")
                    paused = receive()
                    self.assertEqual([(j["id"], j["paused"]) for j in paused["jobs"]], [("J1.2", True)])
                    self.ask("resume")
                    self.ask("wait", "J1.1", "--for", "15s")
                    progress = self.ask("progress", "--project", "fan-noise")
                    self.assertEqual((progress["percent"], progress["done"], progress["paused"]), (50, 1, 1))
                    batch = self.ask("progress", "--batch", "J1", "--eta")
                    self.assertEqual((batch["batch"], batch["project"], batch["percent"]), ("J1", "fan-noise", 50))
                    self.assertEqual(batch["etaStatus"], "unavailable")
                    self.assertIsNone(batch["remainingSeconds"])
                    self.assertIsNone(batch["estimatedFinishAt"])
                    self.ask("resume", "J1.2")
                    self.ask("wait", "J1", "--for", "15s")
                    for _ in range(100):
                        frame = receive()
                        if frame["progress"]["remaining"] == 0:
                            break
                    self.assertEqual(frame["progress"]["percent"], 100)
                    self.assertEqual(self.ask("progress")["done"], 2)
                finally:
                    watch.terminate()
            self.ask("pause")
            self.ask("again", "J1.1")
            self.ask("submit", "TipSweep.java", "--project", "snap-clip", *CPU)
            batch = self.ask("progress", "--batch", "J1")
            self.assertEqual((batch["total"], batch["done"], batch["waiting"]), (2, 1, 1))
            self.assertNotIn("remainingSeconds", batch)
            rows = self.ask("progress", "--all-projects", "--eta")
            self.assertEqual([item["project"] for item in rows], ["fan-noise", "snap-clip"])
            self.assertEqual(rows[0]["now"], rows[1]["now"])
            self.assertEqual([item["total"] for item in rows], [3, 1])
            self.ask("resume")
            self.ask("wait", "J2", "J3", "--for", "15s")
            self.assertEqual(self.ask("progress", "--batch", "J1", "--eta")["etaStatus"], "finished")

    def test_numbered_sweeps_and_concurrent_submissions(self):
        (self.project / "comsolq.toml").write_text('[project]\ncode = "fn"\nname = "fan-noise"\n', encoding="utf-8")
        with self.running():
            self.ask("pause")
            start = Barrier(4, timeout=10)

            def submit(length):
                start.wait()
                return self.ask("submit", "TipSweep.java", f"length={length}[mm]", "--round", "8",
                                "--task-key", "blade", "--set-key", f"length-{length}", *CPU)["data"]

            with ThreadPoolExecutor(max_workers=start.parties) as clients:
                reports = list(clients.map(submit, [60, 70, 60, 70]))
            created = [job for report in reports for job in report["jobs"]]
            self.assertCountEqual(created, ["J1", "J2"])
            self.assertCountEqual([job for report in reports for job in report["duplicates"]], created)
            listed = self.ask("list", "--project-code", "FN", "--round", "8")["jobs"]
            self.assertCountEqual([job["experiment"]["id"] for job in listed], ["FN8.1.1", "FN8.1.2"])
            by_key = {job["experiment"]["parameterKey"]: job["id"] for job in listed}
            self.assertEqual(set(by_key), {"length-60", "length-70"})

            cases = self.project / "cases.csv"
            cases.write_bytes(b"task_key,set_key,length\nblade,length-70,70[mm]\nblade,length-60,60[mm]\n")
            sweep = ("submit", "TipSweep.java", "--runs", cases, *CPU)
            repeated = self.ask(*sweep, "--round", "8")["data"]
            self.assertEqual(repeated["duplicates"], [by_key["length-70"], by_key["length-60"]])
            for extra in (["--dry-run"], []):
                batch = self.ask(*sweep, "--new-round", *extra)["data"]
                self.assertEqual(batch["jobs"], ["J3.1", "J3.2"])
                self.assertEqual([j["displayId"] for j in batch["experiments"]], ["FN9.1.1", "FN9.1.2"])
            self.assertEqual(self.show("J3.1")["params"], {"length": "70[mm]"})
            self.ask("submit", "TipSweep.java", "length=80[mm]", "--experiment", "FN9.1.1", *CPU, code=2)
            self.assertEqual(self.query("SELECT count(*) FROM job"), [(4,)])
            self.assertEqual(self.query("SELECT id FROM attempt"), [])

    def test_batch(self):
        batch = ("submit", "TipSweep.java", "--each", "length=60[mm],70[mm]", "--keep-model", *CPU)
        members = ["J1.1", "J1.2"]
        job = self.home / "jobs/J1"
        with self.running():
            self.ask("pause")
            preview = self.ask(*batch, "--dry-run")["data"]
            self.assertTrue(preview["dryRun"])
            self.assertEqual(preview["jobs"], members)
            self.assertCountEqual([j["id"] for j in preview["plan"]], members)
            for item in preview["plan"]:
                self.assertIn("paused", item["why"].lower())
                self.assertIsNone(item["start"])
                self.assertIsNone(item["end"])
            self.assertEqual(self.query("SELECT id FROM submission"), [])
            self.assertFalse(job.exists())
            self.assertEqual(self.ask(*batch)["data"]["jobs"], members)
            repeated = self.ask(*batch)["data"]
            self.assertEqual((repeated["id"], repeated["jobs"], repeated["duplicates"]), ("J1", [], members))
            self.assertEqual(self.query("SELECT id FROM job ORDER BY id"), [(m,) for m in members])
            (self.project / "TipSweep.java").write_bytes(b"//REPLAY fail\n" + SCRIPT)
            self.assertEqual((job / "original/TipSweep.java").read_bytes(), SCRIPT)

            self.assertCountEqual([j["id"] for j in self.ask("list", "--mine")["jobs"]], members)
            self.assertEqual(self.ask("list", "--mine", cwd=self.other)["jobs"], [])
            self.assertEqual(self.ask("files", "--mine", cwd=self.other)["folders"], [])
            denied = self.ask("set", "J1", "--priority", "low", cwd=self.other, code=2)
            self.assertIn("--any", denied["error"])
            self.ask("pause", "J1")
            self.ask("resume")
            change = self.ask("set", "J1.1", "--priority", "high")
            self.assertEqual(self.show("J1.1")["priority"], "high")
            self.ask("undo", change["undo"])
            self.assertEqual(self.show("J1.1")["priority"], "medium")
            pending = self.ask("wait", "J1", "--for", "0s", code=4)["data"]
            self.assertEqual([j["id"] for j in pending["jobs"]], members)
            self.assertTrue(all(j["paused"] and j["state"] == "waiting" for j in pending["jobs"]))
            self.assertEqual(self.query("SELECT id FROM attempt"), [])
            self.ask("resume", "J1")
            # Waiting from the other project observes completion without reading the submitter's mail.
            end = self.ask("wait", "J1", "--for", "15s", cwd=self.other)
            self.assertEqual([(j["id"], j["state"]) for j in end["data"]["jobs"]], [(m, "done") for m in members])
            self.assertEqual(end["data"]["messages"], [])
            self.assertIn("2 of 2 done", end["message"])

        with self.running():
            letter, = self.ask("inbox")["data"]["messages"]
            self.assertEqual((letter["kind"], letter["submission"], letter["read"]), ("ended", "J1", False))
            self.assertEqual(self.ask("inbox")["data"]["messages"], [])
            self.assertEqual(self.ask("wait", "J1")["data"]["messages"], [])
            read, = self.ask("inbox", "--all")["data"]["messages"]
            self.assertEqual((read["id"], read["read"]), (letter["id"], True))
            replacement, = self.ask("again", "J1.1", "--dry-run")["data"]["plan"]
            self.assertEqual(replacement["id"], "J2")
            for field in ("machine", "start", "end"):
                self.assertIsNone(replacement[field])
            self.assertEqual(self.query("SELECT id FROM job WHERE latest=1 ORDER BY id"), [(m,) for m in members])
            self.check_files(job, members)

    def check_files(self, job, members):
        listing = self.ask("files", "J1")["files"]
        results = ("tip.csv", "field.png")
        self.assertCountEqual([f["name"] for f in listing if f["category"] == "results"],
                              [f"{member}/{name}" for member in members for name in results])
        self.assertEqual(self.ask("clean", "J1", "results")["data"]["files"], [])
        destination = self.project / "results"
        fetch = ("fetch", "J1", "results", "model", "--to", destination)
        self.ask(*fetch, "--dry-run")
        self.assertFalse(destination.exists())
        self.ask(*fetch, cwd=self.other, code=2)
        self.assertEqual(len(self.ask(*fetch)["data"]["files"]), 6)
        with (destination / "runs.csv").open(encoding="utf-8", newline="") as table:
            rows = [(r["number"], r["state"], json.loads(r["parameters"])["length"]) for r in csv.DictReader(table)]
        self.assertEqual(rows, [("J1.1", "done", "60[mm]"), ("J1.2", "done", "70[mm]")])
        saved = self.manifest("J1")
        self.assertEqual([(j["id"], j["state"], len(j["attempts"])) for j in saved["jobs"]],
                         [(m, "done", 1) for m in members])
        hashes = {f["path"]: f["sha256"] for f in saved["files"] if f["category"] == "results"}
        for member in members:
            self.assertIn("ALL DONE", self.show(member)["log"])
            self.assertFalse((destination / member / "experiment.json").exists())
            for name in results:
                result = job / "results" / member / name
                data = (destination / member / name).read_bytes()
                self.assertEqual(data, result.read_bytes())
                self.assertEqual(hashlib.sha256(data).hexdigest(), hashes[f"{member}/{name}"])
        self.assertEqual(self.query("SELECT count(fetched_at) FROM file WHERE category='results'"), [(4,)])
        tip = job / "results/J1.1/tip.csv"
        exact = ("clean", "--file", "J1/results/J1.1/tip.csv")
        preview = self.ask(*exact, "--dry-run")["data"]
        self.assertEqual(preview["files"], [exact[-1]])
        removed = self.ask(*exact, "--preview", preview["preview"])
        self.assertFalse(tip.exists())
        self.assertTrue((job / "results/J1.2/tip.csv").exists())
        self.ask("undo", removed["undo"])
        clean = ("clean", "J1", "results")
        self.assertEqual(len(self.ask(*clean, "--dry-run")["data"]["files"]), 4)
        self.assertTrue(tip.exists())
        removed = self.ask(*clean)
        self.assertFalse(tip.exists())
        self.assertEqual(self.query("SELECT count(*) FROM file WHERE state='deleted'"), [(4,)])
        self.ask("undo", removed["undo"])
        self.assertEqual(tip.read_bytes(), (destination / "J1.1/tip.csv").read_bytes())
        model = destination / "J1.1/TipSweep-result_store.mph"
        self.assertEqual(self.ask("submit", model, "--study", "std1", *CPU)["data"]["jobs"], ["J2"])
        self.ask("wait", "J2", "--for", "15s")
        self.assertEqual(self.query("SELECT class FROM job_input WHERE job_id='J2'"), [("RunModel.class",)])
        self.ask("fetch", "J2", "--to", "from-model")
        self.assertEqual((self.project / "from-model/tip.csv").read_bytes(), tip.read_bytes())

    def test_zero_exit_without_marker(self):
        (self.project / "TipSweep.java").write_bytes(b"//REPLAY no-marker\n" + SCRIPT)
        with self.running():
            self.ask("submit", "TipSweep.java", "--retries", "0", *CPU)
            end = self.ask("wait", "J1", "--for", "15s", code=1)
            self.assertIn("ALL DONE", end["message"])
            self.assertEqual(self.query("SELECT exit_code FROM attempt"), [(0,)])
            job = self.show("J1")
            self.assertEqual(job["state"], "failed")
            self.assertNotIn("ALL DONE", job["log"])
            self.assertIn("ALL DONE", job["error"])
            self.ask("fetch", "J1", "model", "--to", "unfinished", code=1)
            self.assertTrue((self.project / "unfinished/partial.mph").stat().st_size > 0)
            change = self.ask("clean", "J1", "model")

        with self.running():
            self.assertEqual(self.query("SELECT state FROM file WHERE category='model'"), [("deleted",)])
            self.assertEqual([f["state"] for f in self.manifest("J1")["files"] if f["category"] == "model"], ["deleted"])
            self.ask("undo", change["undo"])
            self.ask("fetch", "J1", "model", "--to", "restored", code=1)
            self.assertEqual((self.project / "restored/partial.mph").read_bytes(),
                             (self.project / "unfinished/partial.mph").read_bytes())
            self.assertEqual([f["state"] for f in self.manifest("J1")["files"] if f["category"] == "model"], ["ready"])

    def slow(self, job, length):
        self.ask("submit", "TipSweep.java", f"length={length}[mm]", *CPU)
        # Wait through the CLI's watch. A busy machine may not have scheduled the job immediately.
        deadline = time.monotonic() + 15
        while True:
            self.ask("wait", job, "--for", "1s", code=4)
            current = self.show(job)
            if current["stage"] == "run" or time.monotonic() >= deadline:
                break
        self.assertEqual((current["state"], current["stage"]), ("running", "run"), current)
        self.assertEqual(current["step"]["total"], 8)
        self.assertIn("[config]", "\n".join(current["log"]))

    def test_cutoff_stops_then_restarts_one_run(self):
        (self.project / "TipSweep.java").write_bytes(b"//REPLAY slow\n" + SCRIPT)
        with self.running():
            (machine,), = self.query("SELECT id FROM machine WHERE address IS NULL")
            self.ask("machine", machine, "--cores", "1")
            self.slow("J1", 60)
            original = self.query("SELECT priority,place FROM job WHERE id='J1'")
            cutoff = ("submit", "TipSweep.java", "length=70[mm]", "--priority", "cutoff", *CPU)
            preview, = self.ask(*cutoff, "--dry-run")["data"]["plan"]
            self.assertEqual(preview["priority"], "cutoff")
            self.assertIn("J1", preview["why"])
            for field in ("machine", "start", "end"):
                self.assertIsNone(preview[field])
            self.assertEqual(self.query("SELECT state FROM job"), [("running",)])
            self.assertEqual(self.query("SELECT cutoff_id FROM attempt"), [(None,)])

            self.assertEqual(self.ask(*cutoff)["data"]["jobs"], ["J2"])
            self.ask("wait", "J2", "--for", "15s")
            self.ask("wait", "J1", "--for", "15s")
            self.assertEqual(self.query("SELECT priority,place FROM job WHERE id='J1'"), original)
            self.assertEqual(self.query("SELECT id,state FROM job ORDER BY id"), [("J1", "done"), ("J2", "done")])
            attempts = self.query("SELECT job_id,number,started_at,ended_at,cutoff_id FROM attempt ORDER BY id")
            self.assertEqual([(job, n, blocker) for job, n, _, _, blocker in attempts],
                             [("J1", 1, "J2"), ("J2", 1, None), ("J1", 2, None)])
            for earlier, later in zip(attempts, attempts[1:]):
                self.assertLessEqual(earlier[3], later[2])
            history = self.ask("timeline")["runs"]
            self.assertEqual(len(history), 3)
            interrupted, = [run for run in history if run["source"] == "Attempt 1"]
            self.assertEqual((interrupted["id"], interrupted["state"], interrupted["priority"]),
                             ("J1", "stopped", "medium"))
            self.assertEqual((interrupted["startMs"], interrupted["endMs"]), attempts[0][2:4])

    def test_restart_and_stop(self):
        (self.project / "TipSweep.java").write_bytes(b"//REPLAY slow\n" + SCRIPT)
        identity = "SELECT id,pid,pid_started_at FROM attempt WHERE job_id='J1'"
        with self.running():
            self.slow("J1", 60)
            original, = self.query(identity)
            self.assertTrue(all(original))
        with self.running():
            self.assertEqual(self.show("J1")["state"], "running")
            self.ask("wait", "J1", "--for", "15s")
            self.assertEqual(self.query(identity), [original])
            self.assertEqual(self.show("J1")["log"].count("ALL DONE"), 1)
            self.slow("J2", 70)
            self.ask("stop", "J2", "--note", "Change the length")
            self.ask("wait", "J2", "--for", "10s", code=3)
            stopped = self.show("J2")
            self.assertEqual((stopped["state"], stopped["note"]), ("stopped", "Change the length"))
            self.assertIn("Stopped.", stopped["log"])
            self.ask("fetch", "J2", "model", "--to", "stopped", code=3)
            self.assertTrue((self.project / "stopped/partial.mph").stat().st_size > 0)
            self.assertEqual(self.query("SELECT attempt_id FROM run_control"), [])
            self.assertEqual(self.query("SELECT job_id,number FROM attempt ORDER BY id"), [("J1", 1), ("J2", 1)])
            self.assertEqual(self.query("PRAGMA foreign_key_check"), [])


if __name__ == "__main__":
    from builder.direct import suite
    suite("jobs", verbosity=2)
