"""Run the real CLI, queue, helper and worker in separate private homes."""
import json
import shutil
import sqlite3
import subprocess
import sys
import time
from contextlib import closing, contextmanager
from pathlib import Path

from . import solver
from .catalog import BY_TAG, PROJECTS, replay
from .node import Node, atomic, require
from .remote import Remote


class Lab:
    def __init__(self, options, report):
        self.options = options
        self.report = report
        self.q = Node("q", options.mode)
        self.root = self.q.root
        self.q.env["COMSOLQ_LAB_PYTHON"] = sys.executable
        self.h = None
        self.ids = {}
        self.sources = {}
        self.nodes = {}
        self.machines = {}
        self.clock = time.monotonic()
        self.progress = {}
        self.wave = 0
        self.events = []
        self.trace("Created private queue", path=str(self.root))

    def trace(self, message, **data):
        row = {"elapsed": round(time.monotonic() - self.clock, 3), "event": message, **data}
        self.events.append(row)
        print(f"{row['elapsed']:8.2f}s  {message}", flush=True)
        with (self.report / "events.jsonl").open("a", encoding="utf-8") as stream:
            stream.write(json.dumps(row) + "\n")

    def rows(self, sql, *args):
        uri = (self.q.home / "runner.db").as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            db.row_factory = sqlite3.Row
            return [dict(row) for row in db.execute(sql, args)]

    def start(self):
        if self.options.ssh:
            self.h = Remote(self.options.ssh, self.options.checkout, self.options.mode)
            config = self.h.link()
        else:
            self.h = Node("h", self.options.mode, self.root)
            self.h.start()
            config = {"ssh": None, "cli": self.h.cli, "env": self.h.env}
        self.nodes = {"q": self.q, "h": self.h}
        self.trace("Helper started", path=str(self.h.root))
        shutil.copy(Path(__file__).with_name("link.py"), self.root)
        atomic(self.root / "link.json", json.dumps(config))
        self.q.start()
        local, = self.q.ask("machine")["machines"]
        self.machines = {"q": local["id"], "h": "lab", "*": "auto"}
        self.q.ask("machine", "add", "Lab", "--ssh", "lab")
        self.online(True)
        require(len(self.h.ask("engine")["machines"]) == 2, "Helper cannot see the queue")
        if self.options.mode == "solver":
            hosts = self.rows("SELECT * FROM machine ORDER BY address IS NOT NULL")
            require(all(m["comsol_path"] and m["comsol_version"] for m in hosts), "COMSOL missing on a host")
            require(hosts[0]["comsol_version"] == hosts[1]["comsol_version"], "COMSOL versions differ")
            if self.options.group != "link":
                require(hosts[0]["gpu_name"] and hosts[0]["gpu_allowed"], "GPU required for the selected scenarios")
        for machine in (local["id"], "lab"):
            self.q.ask("machine", machine, "--cores", "8", "--memory", "16")
        machines = self.rows("SELECT id, core_limit, memory_limit_mb, job_folder FROM machine")
        require(len(machines) == 2 and all(r["core_limit"] == 8 and r["memory_limit_mb"] == 16384
                                          for r in machines), machines)
        for row in machines:
            node = self.h if row["id"] == "lab" else self.q
            role = "h" if node is self.h else "q"
            require(Path(row["job_folder"]).as_posix() == (Path(node.root) / role / "jobs").as_posix(),
                    "A job folder is outside the private test homes")
        self.trace("Both clients connected", machines=self.q.ask("machine")["machines"])

    def check_progress(self):
        # Each call uses a fresh read-only snapshot.
        current = self.rows("SELECT id,percent FROM attempt WHERE purpose='solve' "
                            "AND ended_at IS NULL AND percent IS NOT NULL")
        for row in current:
            require(row["percent"] >= self.progress.get(row["id"], 0), f"Progress fell: {row}")
            self.progress[row["id"]] = row["percent"]

    def pump(self):
        self.check_progress()
        active = self.rows("SELECT job_id FROM attempt WHERE ended_at IS NULL AND purpose='solve' LIMIT 1")
        if active:
            # The CLI deadline includes the initial subscription and its first status reply.
            interval = "4s" if self.options.mode == "solver" else "1s"
            done = self.q.command(["wait", active[0]["job_id"], "--for", interval], timeout=10)
            require(done.returncode in (0, 1, 3, 4, 6), done.stdout)
        else:
            self.q.ask("engine")

    def until(self, reason, probe, timeout=45):
        deadline = time.monotonic() + timeout
        while True:
            result = probe()
            if result:
                return result
            if time.monotonic() >= deadline:
                raise TimeoutError(f"{reason}: {self.rows('SELECT id,state,error_title FROM job ORDER BY rowid DESC LIMIT 8')}")
            self.pump()

    def online(self, expected, *, started=None):
        if expected:
            self.until("Helper online=True", lambda: self.q.ask("machine", "Lab")["online"])
        else:
            self.wait_offline(time.monotonic() if started is None else started)
        self.trace("Link restored" if expected else "Link offline")

    def wait_offline(self, started):
        # A job subscription can block for four seconds even after the link goes down.
        deadline = started + 15
        while (remaining := deadline - time.monotonic()) > 0:
            state = self.q.ask("machine", "Lab", timeout=remaining)
            if time.monotonic() > deadline:
                break
            if not state["online"]:
                return
            self.check_progress()
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            try:
                code = self.q.proc.wait(timeout=min(0.25, remaining))
            except subprocess.TimeoutExpired:
                continue
            raise RuntimeError(f"Queue engine exited during disconnect with code {code}")
        raise TimeoutError("Helper was not reported offline within 15 seconds")

    def reconnect(self):
        (self.root / "offline").unlink(missing_ok=True)
        self.online(True)

    def restart(self):
        self.q.stop()
        self.q.start()
        self.online(True)
        self.trace("Queue engine restarted")

    def prepare(self, *tags):
        items = [BY_TAG[i] for i in tags]
        job = items[0]
        node = self.nodes[job.source]
        names = []
        for item in items:
            if self.options.mode == "solver":
                name, self.sources[item.tag] = solver.prepare(self, item)
            else:
                name, text = replay(item, self.options.pace)
                if self.wave:
                    text = f"// Wave {self.wave}\n" + text
                self.sources[item.tag] = node.put(name, text)
            names.append(name)
        extra = ["--keep-model"] if self.options.mode == "solver" and job.tag == 11 else []
        return ["submit", *names, *extra, "--project", PROJECTS[job.source], "--name", job.work,
                "--machine", self.machines[job.target],
                "--priority", job.priority, "--cores", str(job.cores), "--memory", str(job.memory),
                "--gpu", "on" if job.gpu else "off"]

    def submit(self, *tags, preview=False):
        source = BY_TAG[tags[0]].source
        node = self.nodes[source]
        cmd = self.prepare(*tags)
        if preview:
            before = self.rows("SELECT id FROM job")
            plan = node.ask(*cmd, "--dry-run", timeout=240)["data"]
            require(plan["project"] == PROJECTS[source], plan)
            require(plan["dryRun"] and self.rows("SELECT id FROM job") == before, "Preview committed a job")
            require(not self.rows("SELECT id FROM attempt WHERE cutoff_id IS NOT NULL AND ended_at IS NULL"),
                    "Preview interrupted work")
        data = node.ask(*cmd, timeout=90 + 60 * len(tags))["data"]
        require(len(data["jobs"]) == len(tags) and data["project"] == PROJECTS[source], data)
        self.ids.update(zip(tags, data["jobs"]))
        self.trace(f"Submitted {tags}", jobs=data["jobs"])
        return cmd

    def attempts(self, n):
        return self.rows("SELECT * FROM attempt WHERE job_id=? AND purpose='solve' ORDER BY number", self.ids[n])

    def job(self, n):
        row, = self.rows("SELECT * FROM job WHERE id=?", self.ids[n])
        return row

    def show(self, n):
        row, = self.q.ask("show", self.ids[n], "--log")["data"]["jobs"]
        return row

    def ready(self, n, number=1):
        def check():
            row = self.job(n)
            require(row["ended_at"] is None, f"{n} ended before its gate: {row}")
            runs = self.attempts(n)
            if len(runs) != number or not runs[-1]["pid"] or runs[-1]["stage"] != "run":
                return None
            run = runs[-1]
            node = self.q if run["machine_id"] == self.machines["q"] else self.h
            data = node.ready(run["pid"], n, number)
            if data:
                require(data[0] == n and run["pid_started_at"], (data, run))
                return {**run, "child": data[1]}
            return None

        run = self.until(f"Waiting for {n}.{number}", check, self.budget(n) + 60)
        self.trace(f"{n}.{number} running", pid=run["pid"], machine=run["machine_id"])
        return run

    def budget(self, *tags):
        minimum = 180 if self.options.mode == "solver" else 2
        return int(sum(max(minimum, BY_TAG[n].seconds * self.options.pace) for n in tags)) + 60

    def release(self, *tags):
        for tag in tags:
            target = self.attempts(tag)[-1]["machine_id"]
            node = self.q if target == self.machines["q"] else self.h
            node.release(tag)

    def finish(self, *tags):
        expected = {n: BY_TAG[n].state for n in tags}
        def check():
            remaining = []
            for n, state in expected.items():
                row = self.job(n)
                if row["ended_at"] is None:
                    remaining.append(n)
                else:
                    require(row["state"] == state, (n, state, row))
            return not remaining
        self.until(f"Finish {tags}", check, self.budget(*tags))
        self.trace(f"Finished {tags}", states=expected)

    def snapshot(self):
        if (self.q.home / "runner.db").is_file():
            for table in ("job", "attempt", "event", "event_job", "message", "file", "warning", "machine"):
                atomic(self.report / f"{table}.json", json.dumps(self.rows(f"SELECT * FROM {table}"), indent=2))
        atomic(self.report / "queue.log", self.q.logs())
        if self.h is not None:
            atomic(self.report / "helper.log", self.h.logs())

    def abort(self):
        if self.q.proc is None or self.q.proc.poll() is not None:
            return
        (self.root / "offline").unlink(missing_ok=True)
        for fault in ("transfer", "reply"):
            (self.root / f"drop-{fault}").unlink(missing_ok=True)
        if not (self.q.home / "runner.db").is_file():
            return
        self.q.command(["pause"])
        jobs = [r["id"] for r in self.rows("SELECT id FROM job WHERE ended_at IS NULL")]
        if jobs:
            self.q.ask("stop", *jobs, "--any", "--kill")
            self.until("Cleanup of test jobs", lambda: not self.rows("SELECT id FROM job WHERE ended_at IS NULL"), 60)

    @contextmanager
    def open(self):
        passed = False
        try:
            self.start()
            yield self
            self.snapshot()
            passed = True
        except BaseException:
            for action in (self.snapshot, self.abort):
                try:
                    action()
                except Exception as error:
                    self.trace(f"Cleanup needs attention: {error}")
            raise
        finally:
            clean = passed and not self.options.keep
            try:
                self.q.stop()
            finally:
                if isinstance(self.h, Remote):
                    self.h.close(clean)
                elif self.h:
                    self.h.stop()
            if clean:
                self.q.clean()
            else:
                self.trace("Retained private directories", root=str(self.root))
