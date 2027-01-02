"""Measure a prepared, otherwise idle test Queen from the queue computer."""
import argparse
from contextlib import closing
import hashlib
import json
import math
import os
from pathlib import Path
import shutil
import sqlite3
import statistics
import subprocess
import sys
import time
import uuid

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE.parents[1]))
from backend.engine.database import check
from builder.direct import standalone
from run_history import PARENT


def milliseconds(start):
    return (time.perf_counter() - start) * 1000


def database(path):
    """Time representative metadata transactions in a new database on the scratch drive."""
    samples = []
    python = json.dumps(dict(environment="default", requires=["numpy", "scipy"], inputs=[], outputs=["result.json"]))
    with closing(check.connect(path)) as db:
        db.executescript(check.SCHEMA)
        check.machines(db)
        for n in range(1, 31):
            start = time.perf_counter()
            db.execute("BEGIN IMMEDIATE")
            db.execute("""INSERT INTO submission(id,name,project,agent,machine_id,folder,submitted_at)
                          VALUES (?,'Bench','fan-noise','owner','win',?,?)""", (n, f"J{n}", check.NOW))
            check.add_file(db, n, "original", "workload.py", source="workload.py")
            job = check.add_run(db, n, script="workload.py", gpu_able=0, python=python)
            db.execute("""INSERT INTO job_input(job_id,class,java_io,patterns)
                          VALUES (?,'workload.py',0,'["result.json"]')""", (job,))
            event = db.execute("""INSERT INTO event(time,who,kind,text)
                                  VALUES (?,'owner','submitted','Submitted.')""", (check.NOW,))
            db.execute("INSERT INTO event_job VALUES (?,?)", (event.lastrowid, job))
            before = time.perf_counter()
            db.commit()
            samples.append({"commitMs": milliseconds(before), "transactionMs": milliseconds(start)})
    return dict(sqlite=sqlite3.sqlite_version, samples=samples,
                medianMs={key: statistics.median(s[key] for s in samples) for key in samples[0]})


def overlap(intervals):
    edges = sorted((at, direction) for start, end in intervals if end > start
                   for at, direction in ((start, 1), (end, -1)))
    peak = active = 0
    for _, change in edges:
        active += change
        peak = max(peak, active)
    common = min(end for _, end in intervals) - max(start for start, _ in intervals)
    return dict(peak=peak, allActiveMs=max(0, common) / 1e6)


def concurrency(rows, local):
    by_host = {}
    intervals = []
    for machine in sorted({r["machine"] for r in rows}):
        jobs = [r for r in rows if r["machine"] == machine]
        raw = [(r["startNs"], r["endNs"]) for r in jobs]
        by_host[machine] = overlap(raw)
        if machine == local:
            intervals.extend(raw)
        else:
            # Bound Queen minus helper clock using events bracketing each script.
            low = max(r["dispatchMs"] * 1_000_000 - r["entryNs"] for r in jobs)
            # The Queen timestamps its end event in whole milliseconds on receipt.
            high = min((r["receiptMs"] + 1) * 1_000_000 - r["beforeWriteNs"] for r in jobs)
            if low > high:
                raise RuntimeError("Inconsistent clocks. Repeat with stable clocks.")
            by_host[machine]["clockOffsetBoundsMs"] = [low / 1e6, high / 1e6]
            intervals.extend((start + high, end + low) for start, end in raw)
    return dict(hosts=by_host, combinedLowerBound=overlap(intervals) if len(by_host) > 1 else None)


def full_overlap(trial):
    per_host = all(trial["hosts"][batch["machine"]]["peak"] == len(batch["jobs"])
                   for batch in trial["batches"])
    combined = trial["combinedLowerBound"]
    return per_host and (combined is None or combined["peak"] == len(trial["runs"]))


def synchronized_start(trial):
    # Keep a synchronization wait out of the reported throughput, even for short jobs.
    lead_ms = min(15000, max(2000, 1000 + trial["submitToWaitMs"]))
    target = time.time_ns() + round(lead_ms * 1e6)
    return {name: target - round(statistics.mean(host.get("clockOffsetBoundsMs", [0])) * 1e6)
            for name, host in trial["hosts"].items()}


class Bench:
    def __init__(self, args, db):
        self.args = args
        self.db = db
        self.cwd = args.root / "fan-noise"
        self.cwd.mkdir()
        shutil.copyfile(HERE / "workload.py", self.cwd / "workload.py")
        self.active = set()

    def call(self, *args, timeout=30, allowed=(0,)):
        started = time.perf_counter()
        result = subprocess.run([self.args.cli, *args, "--json"], cwd=self.cwd, stdin=subprocess.DEVNULL,
                                capture_output=True, encoding="utf-8", timeout=timeout)
        elapsed = milliseconds(started)
        if result.returncode not in allowed:
            raise RuntimeError((args, result.returncode, result.stdout[:2000], result.stderr[:2000]))
        return json.loads(result.stdout), elapsed

    def submit(self, machine, phase, count, payload, start_at):
        token = uuid.uuid4().hex
        flags = ["--python", self.args.environment, "--cores", "1", "--memory", "1",
                 "--machine", machine, "--project", "fan-noise", "--request-id", token,
                 "--output", "result.json", "--each", "seed_id=" + ",".join(map(str, range(1, count + 1)))]
        if payload:
            flags.extend(["--input", "payload.bin", "--output", "echo.bin"])
        else:
            flags.extend(["--requires", "numpy,scipy"])
        reply, elapsed = self.call("submit", "workload.py", f"phase={phase}", f"trial={token}",
                                   f"scale={self.args.scale}", f"start_at={start_at}", *flags)
        data = reply["data"]
        self.active.update(data["jobs"])
        if len(data["jobs"]) != count or data["duplicates"]:
            raise RuntimeError(reply)
        return dict(machine=machine, submitMs=elapsed, batch=data["id"], jobs=data["jobs"])

    def wait(self, batches):
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            remaining = max(1, math.ceil(deadline - time.monotonic()))
            reply, _ = self.call("wait", *[b["batch"] for b in batches], "--for", f"{remaining}s",
                                 timeout=remaining + 10, allowed=(0, 1, 3, 4))
            rows = reply["data"]["jobs"]
            ended = [row for row in rows if row["endedAt"] is not None]
            self.active.difference_update(row["id"] for row in ended)
            failed = [row for row in ended if row["state"] != "done"]
            if failed:
                raise RuntimeError(failed)
            if not self.active:
                return
        raise TimeoutError(f"Unfinished jobs: {self.active}")

    def fetch(self, batch, payload):
        dest = self.cwd / batch["batch"]
        _, batch["fetchMs"] = self.call("fetch", batch["batch"], "--to", str(dest))
        paths = list(dest.rglob("result.json"))
        if len(paths) != len(batch["jobs"]):
            raise RuntimeError(f"Unexpected result files for {batch}: {paths}")
        records = []
        for path in paths:
            raw = path.read_bytes()
            row = json.loads(raw)
            job = batch["jobs"][row["seed"] - 1]
            attempt, = self.db.execute("""
                SELECT a.machine_id,a.cores,a.peak_memory_mb,a.started_at,s.submitted_at,f.sha256,
                       (SELECT max(e.time) FROM event_job ej JOIN event e ON e.id=ej.event_id
                        WHERE ej.job_id=j.id AND e.kind='ended')
                FROM attempt a JOIN job j ON j.id=a.job_id JOIN submission s ON s.id=j.submission_id
                JOIN file f ON f.job_id=j.id AND f.category='results'
                WHERE a.job_id=? AND a.purpose='solve' AND (f.path='result.json' OR f.path LIKE '%/result.json')
                """, (job,))
            machine, cores, peak, dispatch, submitted, sha256, receipt = attempt
            if hashlib.sha256(raw).hexdigest() != sha256:
                raise RuntimeError(f"{job}: fetched measurement differs from the recorded result")
            if machine != batch["machine"] or cores != 1:
                raise RuntimeError(f"{job}: unexpected CPU booking {attempt}")
            if any(limit != str(cores) for limit in row["limits"].values()):
                raise RuntimeError(f"{job}: missing thread limits {row['limits']}")
            if payload and (row["sha256"] != hashlib.sha256(payload).hexdigest()
                            or path.with_name("echo.bin").read_bytes() != payload):
                raise RuntimeError(f"{job}: payload changed")
            row.update(id=job, machine=machine, cores=cores, peakMb=peak,
                       dispatchMs=dispatch, receiptMs=receipt, queueMs=dispatch - submitted,
                       scriptMs=(row["beforeWriteNs"] - row["entryNs"]) / 1e6)
            records.append(row)
        if {r["id"] for r in records} != set(batch["jobs"]):
            raise RuntimeError(f"Incorrect seed set for {batch}")
        return records

    def trial(self, phase, machines, count=1, payload=None, starts=None):
        if payload:
            (self.cwd / "payload.bin").write_bytes(payload)
        started = time.perf_counter()
        try:
            batches = [self.submit(machine, phase, count, payload, starts[machine] if starts else 0)
                       for machine in machines]
            self.wait(batches)
        finally:
            if self.active:
                jobs = sorted(self.active)
                self.call("stop", *jobs, "--kill")
                self.call("wait", *jobs, "--for", "20s", allowed=(0, 1, 3))
        elapsed = milliseconds(started)
        rows = [row for batch in batches for row in self.fetch(batch, payload)]
        result = dict(phase=phase, batches=batches, runs=rows, submitToWaitMs=elapsed,
                      jobsPerSecond=len(rows) * 1000 / elapsed)
        if phase == "throughput":
            result.update(concurrency(rows, self.args.local))
            result["fullOverlap"] = full_overlap(result)
            if starts:
                result.update(phase="overlap", startTargetsNs=starts)
                del result["jobsPerSecond"]
            result["overBudget"] = [r["id"] for r in rows if any(
                r[key]["cpuS"] > 1.10 * r[key]["wallS"] + 0.032 for key in ("matmul", "fft"))]
        elif phase == "transfer":
            result["outsideScriptMs"] = elapsed - batches[0]["submitMs"] - rows[0]["scriptMs"]
        return result


def history_view(bench, home):
    """Exercise the same Rust view as the Queen page in a disposable scenario queue."""
    if (os.getenv("COMSOLQ_LAB") != "solver" or home.name != "q"
            or not home.parent.name.startswith("cq48-") or bench.args.cli.resolve().parent != home.parent):
        raise ValueError("History imports require the private two-host test harness.")
    db = bench.db
    if db.execute("SELECT count(*) FROM timeline WHERE source<>''").fetchone()[0]:
        raise RuntimeError("Use a fresh test harness without imported history.")

    def sample():
        total, = db.execute("SELECT count(*) FROM timeline").fetchone()
        durations = []
        for _ in range(4):
            view, elapsed = bench.call("timeline", "--slots", timeout=120)
            clips = sum(len(lane["clips"]) for lane in view["schedule"]["lanes"])
            durations.append(elapsed)
        return dict(total=total, clips=clips, firstMs=durations[0], warmMs=durations[1:],
                    medianMs=statistics.median(durations[1:]))

    before = sample()
    now = time.time_ns() // 1_000_000
    runs = []
    for n in range(1, check.JOBS + 1):
        end = now - n * 1000
        runs.append(dict(source="", id=f"J{n}", name=f"Seed {n}", project="fan-noise", python=True,
                         machine=bench.args.local, machineName="Lab", cores=1, startMs=end - 900, endMs=end,
                         state="done", replay=False))
    path = bench.cwd / "history.json"
    path.write_text(json.dumps(dict(total=len(runs), runs=runs)), encoding="utf-8")
    _, elapsed = bench.call("timeline", "import", path.name, "--source", "Load test", "--as", "owner", timeout=120)
    after = sample()
    if after["total"] != before["total"] + len(runs) or after["clips"] <= before["clips"]:
        raise RuntimeError(f"Missing history in schedule: {before} -> {after}")
    return dict(added=len(runs), importMs=elapsed, before=before, after=after)


def measure(args, record):
    path = args.root / "results.json"

    def save():
        path.write_text(json.dumps(record, indent=2, allow_nan=False), encoding="utf-8")

    if args.phase in ("all", "database"):
        record["database"] = database(args.root / "scratch.db")
        save()
        if args.phase == "database":
            return
    home = Path(os.environ["COMSOLQ_HOME"]).resolve(strict=True)
    if home == (Path.home() / ".comsol-runner").resolve() or home in (args.root, *args.root.parents):
        raise ValueError("Use a test COMSOLQ_HOME and separate scratch root.")
    machines = {"local": [args.local], "remote": [args.remote], "combined": [args.local, args.remote]}
    groups = list(machines.values()) if args.host == "all" else [machines[args.host]]
    targets = list(dict.fromkeys(machine for group in groups for machine in group))
    with closing(sqlite3.connect((home / "runner.db").as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("SELECT count(*) FROM job WHERE ended_at IS NULL").fetchone()[0]:
            raise RuntimeError("The test queue has unfinished work.")
        for target in targets:
            row = db.execute("SELECT address IS NULL FROM machine WHERE id=? AND removed_at IS NULL",
                             (target,)).fetchone()
            if row != (target == args.local,):
                raise ValueError(f"Unexpected machine ID or location: {target}")
        bench = Bench(args, db)

        def trial(*params, **kwargs):
            result = bench.trial(*params, **kwargs)
            record["trials"].append(result)
            save()
            print(result["phase"], [b["batch"] for b in result["batches"]],
                  f'{result["submitToWaitMs"]:.1f} ms', result.get("hosts", ""), file=sys.stderr, flush=True)
            return result

        for _ in range(args.repeats):
            if args.phase in ("all", "worker"):
                for machine in targets:
                    trial("worker", [machine])
            if args.phase in ("all", "transfer"):
                for order in ((4096, 1048576), (1048576, 4096), (4096, 1048576)):
                    for size in order:
                        data = os.urandom(size)
                        for machine in targets:
                            trial("transfer", [machine], 1, data)
            if args.phase in ("all", "throughput"):
                for group in groups:
                    for count in args.counts:
                        natural = trial("throughput", group, count)
                        if not natural["fullOverlap"]:
                            trial("throughput", group, count, starts=synchronized_start(natural))
        if args.phase == "history" or (args.phase == "all" and os.getenv("COMSOLQ_LAB") == "solver"):
            record["history"] = history_view(bench, home)
            save()
    if any(t.get("overBudget") for t in record["trials"]):
        raise RuntimeError("Numerical work exceeded the single-core budget. See overBudget in results.json.")
    if any(t["phase"] == "overlap" and not t["fullOverlap"] for t in record["trials"]):
        raise RuntimeError("The synchronized jobs did not all overlap. See results.json.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--local", required=True)
    parser.add_argument("--remote")
    parser.add_argument("--environment", default="default")
    parser.add_argument("--host", choices=["local", "remote", "combined", "all"])
    parser.add_argument("--phase", choices=["all", "worker", "transfer", "throughput", "database", "history"],
                        default="all")
    parser.add_argument("--counts", type=lambda s: list(map(int, s.split(","))), default=[1, 2, 4, 8])
    parser.add_argument("--scale", type=float, default=1)
    parser.add_argument("--repeats", type=int, default=1)
    args = parser.parse_args()
    args.host = args.host or ("all" if args.remote else "local")
    if args.host != "local" and (not args.remote or args.local == args.remote):
        parser.error("Specify distinct local and remote machine IDs.")
    if not args.cli.is_absolute() or not args.cli.is_file():
        parser.error("Give the absolute path to the test CLI.")
    if not 0 < args.scale <= 10 or not 1 <= args.repeats <= 20 or any(n not in (1, 2, 4, 8) for n in args.counts):
        parser.error("Use counts from 1,2,4,8, a scale in (0,10] and 1 to 20 repeats.")
    args.root = args.root.resolve()
    args.root.mkdir(parents=True, exist_ok=True)
    if any((args.root / name).exists() for name in ("results.json", "scratch.db", "fan-noise")):
        parser.error("Use a fresh scratch root.")
    with standalone("python-bench") as history:
        run = history.run_id if history else os.environ[PARENT]
        record = dict(run=run, environment=args.environment, scale=args.scale, trials=[])
        measure(args, record)
        print(json.dumps(record, allow_nan=False))


if __name__ == "__main__":
    main()
