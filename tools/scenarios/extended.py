"""Extra exercises have separate queues and never affect the 48-job accounting."""
import ctypes
import os
import subprocess
import time

from .audit import outputs, settled
from .catalog import BY_TAG, PROJECTS, ROOT
from .node import atomic, require


def boundaries(lab):
    queue = lab.machines["q"]
    source = (ROOT / "docs/agents/TipSweep.java").read_text("utf-8")

    def script(n, case):
        name = f"Variant{n}"
        file = name + ".java"
        lab.q.put(file, f"//REPLAY {case}\n" + source.replace("TipSweep", name))
        return ["submit", file, "--project", PROJECTS["q"], "--machine", queue, "--memory", "4", "--cores", "2"]

    lab.q.ask(*script(0, "compile-error"), code=2)
    lab.q.ask(*script(1, "table"), "invalid=7", code=2)
    require(not lab.rows("SELECT id FROM job"), "Invalid input created work")
    for n, gpu in [(2, "auto"), (3, "on")]:
        cmd = script(n, "gpu-memory")
        key, = lab.q.ask(*cmd, "--gpu", gpu)["data"]["jobs"]
        lab.q.ask("wait", key, "--for", "30s", code=0 if gpu == "auto" else 1)
        modes = [r["gpu"] for r in lab.rows("SELECT gpu FROM attempt WHERE job_id=? ORDER BY number", key)]
        require(modes == ([1, 0] if gpu == "auto" else [1]), (key, modes))
    lab.submit(21)
    lab.finish(21)
    for n, case in enumerate(("missing", "blank", "no-numbers"), 4):
        key, = lab.q.ask(*script(n, case))["data"]["jobs"]
        lab.q.ask("wait", key, "--for", "30s", code=1)
    require(lab.q.ask("machine", queue)["paused"], "No pause after three distinct scripts failed")
    lab.q.ask("machine", queue, "--resume")
    lab.q.ask("pause")
    for tag in (29, 30, 32):
        lab.submit(tag)
    lab.q.ask("stop", lab.ids[29], lab.ids[30], "--waiting-only")
    require(all(lab.job(tag)["state"] == "stopped" and not lab.attempts(tag) for tag in (29, 30)), lab.ids)
    require(lab.job(32)["state"] == "waiting", "An unselected job was removed")
    lab.q.ask("resume")
    lab.ready(32)
    denied = lab.prepare(35)
    denied[denied.index("--cores") + 1] = "9"
    lab.q.ask(*denied, code=2)
    require(lab.job(32)["state"] == "running", "Impossible Cutoff interrupted a solve")
    lab.release(32)
    lab.finish(32)
    settled(lab)
    lab.trace("Verified GPU policy, validation, machine pause and selected stops")


def remote_memory(lab):
    for machine in (lab.machines["q"], "lab"):
        lab.q.ask("machine", machine, "--memory", "8")
    cmd = lab.prepare(40)
    cmd[cmd.index("--machine") + 1] = "lab"
    lab.ids[40], = lab.h.ask(*cmd)["data"]["jobs"]
    remote = lab.ready(40)
    tree = [remote["pid"], remote["child"]]
    require(remote["machine_id"] == "lab" and lab.h.living(tree) == tree, remote)
    lab.h.request(remote["pid"])
    lab.finish(40)
    require(lab.h.killed(remote["pid"]) == remote["pid_started_at"], "Wrong remote kill")
    lab.until("Remote process group exit", lambda: not lab.h.living(tree), 10)
    require("9 GB" in lab.show(40)["error"], "Missing remote failure notice")
    repeated, = lab.h.ask(*cmd)["data"]["jobs"]
    # A failed attempt is not a calibration sample. Verify the new run against its own working set.
    lab.ids[40] = repeated
    retry = lab.ready(40)
    lab.h.request(retry["pid"])
    lab.finish(40)
    require(lab.attempts(40)[0]["peak_memory_mb"] >= 9216, "Missing repeated physical peak")
    settled(lab)
    lab.trace("Verified remote memory stop and saved measurement")


def observed_growth(lab):
    for machine in (lab.machines["q"], "lab"):
        lab.q.ask("machine", machine, "--memory", "8")
    lab.submit(40)
    run = lab.ready(40)
    pid = run["pid"]
    tree = [pid, run["child"]]
    require(lab.q.living(tree) == tree, run)
    atomic(lab.q.home / "pressure", "stop")
    lab.q.ask("wait", lab.ids[40], "--for", "2s", code=4)
    atomic(lab.q.home / f"sample-{pid}", "observe")
    lab.until("Bounded working-set growth", lambda: lab.job(40)["ended_at"], 20)
    before, after, scaled = map(int, (lab.q.home / f"growth-{pid}").read_text("ascii").split())
    lab.trace("Measured working set and applied scale", beforeMB=before, afterMB=after, scaledMB=scaled)
    require(after - before >= 18 and scaled == (after - before) * 512, "Missing working-set change")
    require(lab.q.killed(pid) == run["pid_started_at"], "Worker did not request termination")
    lab.until("Observed process tree exit", lambda: not lab.q.living(tree), 8)
    attempt, = settled(lab)
    require(lab.job(40)["state"] == "failed" and attempt["request_mb"] is None, attempt)
    message = lab.show(40)["error"]
    require("at least" in message and "8 GB" in message and "requested" not in message, message)


def cpu_load(lab):
    queue = lab.machines["q"]
    lab.q.ask("machine", queue, "--cores", "16")
    reading = lab.q.home / "pressure"
    atomic(reading, "cpu")
    try:
        cmd = lab.prepare(21)
        cmd[cmd.index("--cores") + 1] = "9"
        lab.ids[21], = lab.q.ask(*cmd)["data"]["jobs"]
        lab.q.ask("wait", lab.ids[21], "--for", "2s", code=4)
        require(not lab.attempts(21), "Nine cores were assigned with only eight available")
    finally:
        reading.unlink(missing_ok=True)
    lab.until("External CPU load cleared", lambda: lab.attempts(21), 60)
    lab.finish(21)
    attempt, = settled(lab)
    require(attempt["cores"] == 9, attempt)
    lab.trace("Reused cores after external load cleared")


def pressure(lab, source="pressure"):
    lab.submit(15)
    first = lab.ready(15)
    reading = lab.q.home / source
    metric = "commit" if source == "commit-pressure" else "current"

    def set_pressure(level):
        atomic(reading, level)
        lab.until(f"Read {metric} {level}", lambda: lab.q.ask("recording")[metric][lab.machines["q"]]["pressure"] == level)

    try:
        set_pressure("hold")
        lab.submit(41)
        if source == "commit-pressure":
            lab.finish(41)
        else:
            lab.q.ask("wait", lab.ids[41], "--for", "2s", code=4)
            require(lab.job(41)["state"] == "waiting" and not lab.attempts(41), "Started under RAM pressure")
        sample = lab.q.home / f"sample-{first['pid']}"
        atomic(sample, "request")
        lab.until("Job overrun", lambda: lab.attempts(15)[0]["peak_memory_mb"] >= 9216)
        set_pressure("freeze")
        if source == "commit-pressure":
            set_pressure("stop")
            lab.q.ask("wait", lab.ids[15], "--for", "2s", code=4)
            require(not lab.attempts(15)[0]["frozen_at"], "Commit alone froze the job")
            sample.unlink()
            reading.unlink()
            lab.release(15)
            lab.finish(15, 41)
            require(len(settled(lab)) == 2, "Commit alone interrupted a job")
            return
        lab.until("Pressure freeze", lambda: lab.attempts(15)[0]["frozen_at"])
        require(lab.q.living([first["pid"]]), "Frozen process disappeared")
        set_pressure("stop")
        lab.until("Pressure requeue", lambda: lab.attempts(15)[0]["requeued_why"] == "no room")
        require(not lab.q.living([first["pid"]]), "Pressure stop left a process")
        sample.unlink()
    finally:
        reading.unlink(missing_ok=True)
    lab.ready(15, 2)
    lab.release(15)
    lab.finish(15, 41)
    require(len(settled(lab)) == 3, "Unexpected pressure retry")
    lab.trace("Verified hold, freeze, termination and recovery")


def rss(process):
    if os.name != "nt":
        return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(process.pid)])) * 1024

    class Counters(ctypes.Structure):
        _fields_ = [("size", ctypes.c_uint32), ("faults", ctypes.c_uint32),
                    ("peak", ctypes.c_size_t), ("working", ctypes.c_size_t),
                    ("other", ctypes.c_size_t * 6)]

    info = Counters()
    info.size = ctypes.sizeof(info)
    if not ctypes.windll.psapi.GetProcessMemoryInfo(ctypes.c_void_p(process._handle), ctypes.byref(info), info.size):
        raise ctypes.WinError()
    return info.working


def soak(lab, hours):
    end = time.monotonic() + hours * 3600
    tags = (9, 10, 11, 12, 19, 20, 26)
    while time.monotonic() < end:
        lab.wave += 1
        lab.q.ask("pause")
        for n in tags:
            lab.submit(n)
        lab.q.ask("resume")
        if lab.wave % 3 == 0:
            (lab.root / "offline").touch()
            lab.online(False)
            lab.reconnect()
        lab.finish(*tags)
        lab.until("Release all jobs", lambda: not lab.rows("SELECT attempt_id FROM run_control"))
        for n in tags:
            submission, = lab.rows("SELECT * FROM submission WHERE id=?", lab.job(n)["submission_id"])
            outputs(lab, BY_TAG[n], lab.ids[n], submission)
        lab.trace(f"Wave {lab.wave} verified", rssBytes=rss(lab.q.proc),
                  databaseBytes=(lab.q.home / "runner.db").stat().st_size,
                  remainingSeconds=max(0, round(end - time.monotonic())))
        if lab.wave % 6 == 0:
            lab.restart()
    require(len(settled(lab)) == lab.wave * len(tags), "Extra attempts during soak")
    lab.trace("Soak complete", waves=lab.wave)
