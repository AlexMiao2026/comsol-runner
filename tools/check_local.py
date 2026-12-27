"""Level 4, Windows only. Run after cargo build when changing real COMSOL execution.

Run py -3 tools/check_local.py on an idle local COMSOL 6.4 installation. Allow several
minutes and two cores. Check TipSweep, its saved model and, when available, cuDSS.
Add --restart to first restart the engine during a separate CPU sweep through the queue.
All jobs run in sequence in a fresh queue. Keep the temporary folder on failure.
"""

import argparse
import csv
import ctypes
import json
import math
import os
import shutil
import sqlite3
import subprocess
import tempfile
import time
from contextlib import ExitStack, closing, contextmanager
from pathlib import Path

from scratch import scratch

ROOT = Path(__file__).resolve().parent.parent
DEBUG = ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "debug"
COMSOL = Path("C:/Program Files/COMSOL/COMSOL64/Multiphysics")
SCRIPT = "TipSweep.java"
MODEL = "TipSweep-result_store.mph"


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def check_processes(pid=None):
    tasks = subprocess.check_output(
        ["tasklist", "/fi", "IMAGENAME eq comsol*", "/fo", "csv", "/nh"], timeout=15
    ).decode("ascii", errors="replace")
    busy = [(row[0].lower(), int(row[1])) for row in csv.reader(tasks.splitlines())
            if row and row[0].lower() in {"comsol.exe", "comsolbatch.exe", "comsolcompile.exe",
                                         "comsolclusterbatch.exe", "comsolmphserver.exe"}]
    expected = [] if pid is None else [("comsolbatch.exe", pid)]
    check(busy == expected, f"Expected local COMSOL processes {expected}. Found {busy}.")


def check_process_identity(pid, created, name):
    # No test handle to the named job or solver may keep either alive across the restart.
    check_processes(pid)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenJobObjectW.restype = kernel.OpenProcess.restype = ctypes.c_void_p
    with ExitStack() as stack:
        def handle(value):
            if not value:
                raise ctypes.WinError(ctypes.get_last_error())
            result = ctypes.c_void_p(value)
            stack.callback(kernel.CloseHandle, result)
            return result

        group = handle(kernel.OpenJobObjectW(0x0004, False, name))  # JOB_OBJECT_QUERY
        process = handle(kernel.OpenProcess(0x101000, False, pid))  # SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION
        member = ctypes.c_int()
        if not kernel.IsProcessInJob(process, group, ctypes.byref(member)):
            raise ctypes.WinError(ctypes.get_last_error())
        times = [ctypes.c_uint64() for _ in range(4)]
        if not kernel.GetProcessTimes(process, *(ctypes.byref(t) for t in times)):
            raise ctypes.WinError(ctypes.get_last_error())
        check(member.value and times[0].value == created and kernel.WaitForSingleObject(process, 0) == 0x102,
              f"PID {pid} no longer matches the live process in {name}.")


@contextmanager
def engine_process(root, env):
    # An engine normally leaves its children running on exit. Contain even a hung
    # compiler in a private Windows job so a test timeout cannot leave it behind.
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = ctypes.c_void_p
    group = ctypes.c_void_p(kernel.CreateJobObjectW(None, None))
    if not group:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        with subprocess.Popen([root / "comsolq-engine.exe"], cwd=root, env=env,
                              stdin=subprocess.DEVNULL) as engine:
            try:
                if not kernel.AssignProcessToJobObject(group, ctypes.c_void_p(engine._handle)):
                    raise ctypes.WinError(ctypes.get_last_error())
                yield engine
                check(engine.wait(timeout=15) == 0, "The test engine did not exit cleanly.")
                check_processes()
            finally:
                if not kernel.TerminateJobObject(group, 1):
                    raise ctypes.WinError(ctypes.get_last_error())
                if engine.poll() is None:
                    engine.kill()
    finally:
        kernel.CloseHandle(group)


def table(path):
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = [[float(value) for value in row] for row in csv.reader(stream)
                if row and not row[0].lstrip().startswith("%")]
    check([row[0] for row in rows] == list(range(50, 401, 50)), f"Wrong frequencies in {path}: {rows}")
    check(len(rows[0]) > 1 and all(len(row) == len(rows[0]) and all(math.isfinite(x) and x > 0 for x in row)
                                  for row in rows), f"Invalid tip displacement in {path}: {rows}")
    return rows


def compare(reference, actual, name, *, rel_tol=1e-6):
    largest = 0.
    check(len(reference) == len(actual), f"{name} has a different number of rows.")
    for expected, row in zip(reference, actual):
        check(len(expected) == len(row), f"{name} has a different number of columns at {expected[0]} Hz.")
        for column, (a, b) in enumerate(zip(expected, row), 1):
            check(math.isclose(a, b, rel_tol=rel_tol),
                  f"{name} disagrees at {row[0]} Hz, column {column}. CPU {a}, got {b}, tolerance {rel_tol:g}.")
            largest = max(largest, abs(a - b) / a)
    print(f"{name} matches CPU at all eight frequencies. Largest relative difference {largest:.3g}.", flush=True)


def attempt(home, job):
    uri = (home / "runner.db").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as db:
        rows = db.execute("""SELECT a.id, a.number, a.pid, a.pid_started_at, a.started_at, c.group_name,
                                    a.exit_code, a.ended_at, a.peak_memory_mb, a.peak_reserved_mb
                             FROM attempt a LEFT JOIN run_control c ON c.attempt_id=a.id
                             WHERE a.job_id=? AND a.purpose='solve'""", (job,)).fetchall()
    check(len(rows) == 1, f"Expected one solve attempt for {job}. Found {rows}.")
    return rows[0]


def frequency(item):
    return next((float(line.split()[3]) for line in reversed(item["log"])
                 if line.startswith("Parameter freq = ")), 0.)


def restart_during_sweep(home, command, job, engine, start):
    def current():
        item, = command("show", job, "--log", "--lines", "2000")["data"]["jobs"]
        return item

    # Use the CLI watch to wait for a real solver step, past model setup.
    deadline = time.monotonic() + 150
    while True:
        command("wait", job, "--for", "1s", allowed=(4,))
        item = current()
        hz = frequency(item)
        if hz >= 100 or time.monotonic() >= deadline:
            break
    check(item["state"] == "running" and item["stage"] == "run" and 100 <= hz < 400
          and item["step"]["total"] == 8, f"Missed the sweep for {job} at {hz:g} Hz. {item['step']}")
    identity = attempt(home, job)[:6]
    number, sequence, pid, created, _, group = identity
    check(sequence == 1 and all(identity) and group.startswith("Local\\comsolq-"), f"Invalid attempt {identity}.")
    check_process_identity(pid, created, group)
    print(f"{job} attempt {number}, PID {pid}, created {created}, group {group}. Stopping at {hz:g} Hz.", flush=True)
    command("engine", "stop")
    check(engine.wait(timeout=15) == 0, "The first engine did not stop cleanly.")
    check_process_identity(pid, created, group)
    stopped = time.time_ns() // 1_000_000
    other = start()
    check(other.pid != engine.pid and attempt(home, job)[:6] == identity, "Expected a new engine and the same solve.")
    check_process_identity(pid, created, group)
    recovered = current()
    resumed = frequency(recovered)
    check(recovered["state"] == "running" and hz <= resumed < 400 and "ALL DONE" not in recovered["log"],
          f"Expected to recover a live sweep. Found {resumed:g} Hz and state {recovered['state']}.")
    print(f"Engines {engine.pid} and {other.pid} saw the same live solve. Recovered at {resumed:g} Hz.", flush=True)
    return identity, stopped


def check_recovery(home, job, item, identity, stopped):
    row = attempt(home, job)
    check(row[:5] == identity[:5] and row[5:7] == (None, 0) and all(row[7:]), f"Unexpected final attempt {row}.")
    check(frequency(item) == 400 and item["step"] == {"done": 8, "total": 8}, f"Incomplete sweep for {job}.")
    logs = home / "jobs" / job / "logs"
    check("COMSOL exit code: 0." in (logs / "runner.log").read_text("utf-8"), "Missing COMSOL exit code.")
    with (logs / "usage.csv").open(encoding="utf-8", newline="") as stream:
        samples = list(csv.DictReader(stream))
    for after in (False, True):
        check(any((int(s["unix_ms"]) >= stopped) == after and int(s["memory_mb"]) > 0
                  and int(s["reserved_mb"]) > 0 and int(s["cap_mb"]) > 0 for s in samples),
              f"Missing capped memory samples {'after' if after else 'before'} restart. {samples}")
    print(f"{job} reached 400 Hz. Exit 0, {len(samples)} samples, peak RAM {row[8]} MB, reserved {row[9]} MB.",
          flush=True)


def run(root, restart):
    home, project = root / "q", root / "fan-noise"
    home.mkdir()
    project.mkdir()
    (project / "AGENTS.md").touch()
    shutil.copyfile(ROOT / "docs/agents" / SCRIPT, project / SCRIPT)
    for program in ("comsolq.exe", "comsolq-engine.exe"):
        shutil.copyfile(DEBUG / program, root / program)
    # Keep session IDs, notification settings and replay out of real test runs.
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "PATH", "ProgramFiles", "ProgramData") if k in os.environ}
    env.update(COMSOLQ_HOME=str(home), TMP=str(root), TEMP=str(root), HOME=str(root), USERPROFILE=str(root),
               APPDATA=str(root), LOCALAPPDATA=str(root))

    def command(*args, timeout=30, allowed=(0,)):
        result = subprocess.run([root / "comsolq.exe", *args, "--json"], cwd=project, env=env,
                                stdin=subprocess.DEVNULL, capture_output=True, encoding="utf-8", timeout=timeout)
        check(result.returncode in allowed, f"{args} exited {result.returncode}. {result.stdout} {result.stderr}")
        return json.loads(result.stdout)

    def solve(name, source, *options, gpu="off"):
        check_processes()
        print(f"Submitting {source} with two cores, GPU {gpu}.", flush=True)
        submit = command("submit", source, "--machine", "win", "--cores", "2", "--gpu", gpu,
                         *options, timeout=180)["data"]
        job, = submit["jobs"]
        if restart:
            identity, stopped = restart_during_sweep(home, command, job, engine, start)
        wait = command("wait", job, "--for", "5m", timeout=320, allowed=(0, 1, 3, 4, 6))
        item, = command("show", job, "--log", "--lines", "2000")["data"]["jobs"]
        check(wait["code"] == 0 and item["state"] == "done", f"{wait['message']} {item}")
        check(item["id"] == job and item["machine"] == "win" and item["cores"] == 2
              and Path(item["folder"]).resolve() == home / "jobs" / job, f"Unexpected placement for {job}.")
        log = item["log"]
        check(log.count("ALL DONE") == log.count("[steps] 8") == sum(line.startswith("[config] ") for line in log) == 1,
              f"Missing or repeated markers for {job}. Check {item['folder']}.")
        if restart:
            check_recovery(home, job, item, identity, stopped)
        check(any(line.startswith("Using cuDSS") for line in log) == (gpu == "on"),
              f"Unexpected solver for {job}. Check {item['folder']}.")
        target = project / name
        kinds = ["results", "model"] if "--keep-model" in options else ["results"]
        command("fetch", job, *kinds, "--to", target)
        check((target / "field.png").read_bytes().startswith(b"\x89PNG\r\n\x1a\n"), f"Invalid plot for {job}.")
        if "model" in kinds:
            check((target / MODEL).stat().st_size > 0, f"Empty solved model for {job}.")
        rows = table(target / ("tip.csv" if source == SCRIPT else "tbl1.csv"))
        print(f"{job} done. Fetched {len(rows)} rows and field.png into {target}.", flush=True)
        return rows

    def start():
        # Keep the first engine's outer cleanup job open until the second finishes.
        process = stack.enter_context(engine_process(root, env))
        deadline = time.monotonic() + 15
        while True:
            status = command("engine", allowed=(0, 5))
            if status.get("running") or process.poll() is not None or time.monotonic() >= deadline:
                break
        check(status.get("running") and not status["installed"] and Path(status["home"]) == home,
              f"Unexpected engine. {status}")
        return process

    check_processes()
    with ExitStack() as stack:
        engine = start()
        machine, = command("machine")["machines"]
        check(machine["address"] is None and machine["id"] == "win" and machine["version"] == "6.4"
              and Path(machine["comsol"]).resolve() == COMSOL and Path(machine["folder"]).resolve() == home / "jobs"
              and all((COMSOL / "bin/win64" / f"comsol{part}.exe").is_file() for part in ("compile", "batch")),
              f"Expected local COMSOL 6.4 and a private job folder. Got {machine}.")
        print(f"COMSOL {machine['version']} in {COMSOL}. Jobs in {machine['folder']}.", flush=True)
        if restart:
            # The finer mesh gives both engines time to see an active sweep.
            solve("restart", SCRIPT, "hmax=1[mm]")
        else:
            cpu = solve("cpu", SCRIPT, "--keep-model")
            compare(cpu, solve("model", project / "cpu" / MODEL), "Saved model")
            machine, = command("machine")["machines"]
            if machine["gpu"] and machine["gpuAllowed"] and not machine["gpuInUse"]:
                compare(cpu, solve("gpu", SCRIPT, "--again", gpu="on"), "GPU")
            else:
                print("Skipped GPU. No available GPU reported by the local engine.")
        command("engine", "stop")


def test_queue(restart):
    root = Path(scratch("comsol-runner", "cq-live-", create=tempfile.mkdtemp))
    created = root.lstat()
    print(f"Local COMSOL test folder {root}", flush=True)
    try:
        run(root, restart)
    except BaseException:
        print(f"Check failed. Kept {root} for diagnosis.")
        raise
    check(root.resolve(strict=True) == root and os.path.samestat(created, root.lstat()), "Test folder moved.")
    shutil.rmtree(root)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--restart", action="store_true", help="Also check CPU recovery before the regular solves.")
    args = parser.parse_args()
    check(os.name == "nt", "This check needs Windows and local COMSOL 6.4.")
    from builder.direct import standalone
    with standalone("local-restart" if args.restart else "local"):
        if args.restart:
            test_queue(True)
        test_queue(False)


if __name__ == "__main__":
    main()
