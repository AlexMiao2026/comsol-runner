"""Each disruption has an observable prerequisite and a postcondition."""
import json
import random
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor

from .node import DEBUG, EXE, atomic, require
from .solver import numeric_checks


def mix(lab):
    real = lab.options.mode == "solver"
    if real:
        lab.submit(11)
        lab.submit(12)
        lab.finish(11, 12)
        lab.q.ask("fetch", lab.ids[11], "model", "--to", "reference")
    lab.q.ask("pause")
    batch = lab.submit(*range(1, 11), preview=not real)
    duplicate = lab.q.ask(*batch, timeout=720)["data"]
    require(duplicate["duplicates"] == [lab.ids[n] for n in range(1, 11)], duplicate)
    order = list(range(13 if real else 11, 21))
    if lab.options.seed is not None:
        random.Random(lab.options.seed).shuffle(order)
    for n in order:
        lab.submit(n)
    for n in (13, 14, 17, 18):
        lab.q.ask("pause", lab.ids[n], "--any")
    change = lab.q.ask("set", lab.ids[19], "--priority", "high")
    lab.until("Priority update in helper view",
              lambda: lab.h.ask("show", lab.ids[19])["data"]["jobs"][0]["priority"] == "high", 3)
    lab.q.ask("undo", change["undo"])
    places = [lab.job(n)["place"] for n in (19, 15)]
    direction = "--after" if places[0] < places[1] else "--before"
    moved = lab.q.ask("move", lab.ids[19], direction, lab.ids[15])
    require((lab.job(19)["place"] < lab.job(15)["place"]) == (direction == "--before"), moved)
    lab.q.ask("undo", moved["undo"])
    require([lab.job(n)["place"] for n in (19, 15)] == places, "Undo lost the original order")
    require(not lab.rows("SELECT id FROM attempt WHERE purpose='solve' AND ended_at IS NULL"), "Paused queue started work")
    lab.q.ask("resume")
    lab.finish(11, 12)
    for n in (13, 14):
        lab.q.ask("resume", lab.ids[n], "--any")
    lab.ready(15)
    lab.ready(16)
    for n in (17, 18):
        lab.q.ask("resume", lab.ids[n], "--any")
    lab.finish(17, 18)
    lab.release(15, 16)
    lab.finish(*range(1, 21))
    for n in (15, 16):
        require(len(lab.attempts(n)) == 1, "High interrupted a running job")
    if real:
        numeric_checks(lab)
    require(not lab.rows("SELECT * FROM warning"), "Normal models raised warnings")


def identity(row):
    return row["id"], row["pid"], row["pid_started_at"]


def link(lab):
    lab.submit(21)
    lab.finish(21)
    for n in (22, 23, 24):
        lab.submit(n)
    remote, short, local = [lab.ready(n) for n in (22, 23, 24)]
    lab.trace("Disconnecting during two remote solves")
    (lab.root / "offline").touch()
    started = time.monotonic()
    lab.online(False, started=started)
    lab.h.ask("list", code=5)
    lab.h.release(23)
    lab.submit(25)
    lab.submit(26)
    lab.finish(26)
    require(not lab.attempts(25) and lab.job(25)["state"] == "waiting", "Offline target was used")
    require(lab.attempts(26)[0]["machine_id"] == lab.machines["q"], "Auto ignored the free queue host")
    outage = 600 if lab.options.pace == 1 else max(5, 600 * lab.options.pace)
    lab.until("Offline completion", lambda: lab.h.journal(lab.ids[23])["ended"], lab.budget(23))
    while time.monotonic() - started < outage:
        lab.pump()
    retained = lab.h.journal(lab.ids[23])
    require(retained["ended"] and lab.job(23)["ended_at"] is None, "Lost the unacknowledged output")
    require(lab.h.living([remote["pid"], short["pid"]]) == [remote["pid"]], "Offline worker state changed")
    lab.reconnect()
    lab.finish(23, 25)
    require(lab.attempts(23)[0]["heard"] == retained["events"], "Incomplete event catch-up")
    lab.release(22)
    lab.finish(22)
    require(identity(lab.attempts(22)[0]) == identity(remote), "Remote solver was replaced")
    lab.until("Remote releases", lambda: not lab.rows(
        "SELECT * FROM run_control c JOIN attempt a ON a.id=c.attempt_id WHERE a.ended_at IS NOT NULL"))
    # A nominal ten-minute interruption can already have raised the five-minute quiet warning.
    atomic(lab.report / "after-reconnect.json", json.dumps(lab.h.ask("inbox"), indent=2))
    with ThreadPoolExecutor(max_workers=1) as executor:
        seconds = lab.budget(24) + 45
        pending = executor.submit(lab.h.ask, "wait", lab.ids[24], "--for", f"{seconds}s", timeout=seconds + 5)
        try:
            lab.q.ask("wait", lab.ids[24], "--for", "2s", code=4)
            require(not pending.done(), "Helper wait returned early")
            lab.restart()
            require(identity(lab.ready(24)) == identity(local), "Restart changed the active solver")
        finally:
            lab.q.release(24)
        require(pending.result()["data"]["jobs"][0]["state"] == "done", "Helper wait lost the result")
    lab.finish(24)

    (lab.root / "drop-transfer").touch()
    lab.submit(27)
    lab.until("Interrupt second file block", lambda: (lab.root / "hit-transfer").exists(), lab.budget(27))
    lab.online(False)
    require(lab.h.journal(lab.ids[27])["ended"] and not lab.job(27)["ended_at"], "Partial transfer acknowledged")
    lab.reconnect()
    lab.finish(27)

    cmd = lab.prepare(28)
    (lab.root / "drop-reply").touch()
    lab.h.ask(*cmd, code=5)
    require((lab.root / "hit-reply").exists(), "Submission reply was not intercepted")
    lab.online(False)
    original, = lab.rows("SELECT id FROM job WHERE script='Case28.java'")
    lab.ids[28] = original["id"]
    lab.reconnect()
    repeated = lab.h.ask(*cmd)["data"]
    require(repeated["jobs"] == [] and repeated["duplicates"] == [lab.ids[28]], repeated)
    lab.finish(28)


def cutoff(lab):
    for n in (29, 30, 31, 32):
        lab.submit(n)
        lab.ready(n)
    original = {n: lab.job(n)["place"] for n in range(29, 33)}
    lab.submit(38)
    require(lab.job(38)["state"] == "waiting" and not lab.attempts(38), "High took an occupied slot")
    lab.h.ask("pause", lab.ids[38])
    lab.submit(33)
    lab.finish(33)
    require(lab.attempts(33)[0]["machine_id"] == "lab", "Did not use idle helper")
    require(not lab.rows("SELECT * FROM attempt WHERE cutoff_id IS NOT NULL"), "Unnecessary preemption")

    for n, victims in [(34, [30]), (35, [29, 30]), (36, [31])]:
        lab.submit(n, preview=True)
        if n == 36:
            lab.ready(36)
            lab.submit(37)
            require(not lab.attempts(37) and lab.job(37)["state"] == "waiting", "Cutoff displaced a Cutoff")
            lab.release(36)
            lab.finish(37)
        lab.finish(n)
        first = lab.attempts(n)[0]
        stopped = lab.rows("SELECT * FROM attempt WHERE cutoff_id=?", lab.ids[n])
        require(sorted(r["job_id"] for r in stopped) == sorted(lab.ids[i] for i in victims), stopped)
        for row in stopped:
            require(row["ended_at"] <= first["started_at"], "Slots were reused before exit")
        for victim in victims:
            count = 3 if n == 35 and victim == 30 else 2
            restarted = lab.ready(victim, count)
            require(restarted["started_at"] >= first["ended_at"], "Interrupted task resumed early")
            require(lab.job(victim)["place"] == original[victim], "Lost original position")
        lab.trace(f"Cutoff {n} confirmed", interrupted=victims)
    lab.h.ask("resume", lab.ids[38])
    lab.release(29, 30, 31, 32)
    lab.finish(29, 30, 31, 32, 38)
    require(len(lab.rows("SELECT id FROM attempt WHERE cutoff_id IS NOT NULL")) == 4, "Wrong interruption count")


def memory(lab):
    q, h = lab.machines["q"], "lab"
    for machine in (q, h):
        lab.q.ask("machine", machine, "--memory", "8")
    lab.submit(39)
    good = lab.ready(39)
    lab.submit(40)
    bad = lab.ready(40)
    tree = [bad["pid"], bad["child"]]
    require(lab.q.living(tree) == tree, "Missing live parent or dependent")
    lab.submit(41)
    require(lab.job(41)["state"] == "waiting" and not lab.attempts(41), "The follower must wait")
    lab.trace("Injecting 9 GB of RAM into a live worker with an 8 GB machine limit", pids=tree,
              created=bad["pid_started_at"], control=identity(good), steps=good["steps_done"])
    screen = DEBUG / "examples" / f"lab_screen{EXE}"
    with subprocess.Popen([screen, lab.ids[40]], env=lab.q.env, cwd=lab.q.home, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, encoding="utf-8") as watcher:
        try:
            lab.until("Open the running task in Queue", lambda: (lab.q.home / "watching").exists(), 12)
            lab.q.request(bad["pid"])
            lab.finish(40)
            view, _ = watcher.communicate(timeout=3)
            require(watcher.returncode == 0, "Queue did not show a failure")
            atomic(lab.report / "failure-view.json", view)
        finally:
            if watcher.poll() is None:
                watcher.kill()
    require(lab.q.killed(bad["pid"]) == bad["pid_started_at"], "No confirmed worker Kill")
    lab.until("Process tree exit", lambda: not lab.q.living(tree), 8)
    lab.trace("Operating system confirmed both processes exited", pids=tree)
    require(lab.q.living([good["pid"]]) and identity(lab.attempts(39)[0]) == identity(good), "Wrong victim")
    (lab.q.home / "advance-39").touch()
    lab.until("Control job still makes progress", lambda: lab.attempts(39)[0]["steps_done"] >= 2)
    ended = lab.attempts(40)[0]
    require(ended["peak_memory_mb"] >= 9216 and not ended["requeued_why"], ended)
    require(not lab.rows("SELECT path FROM file WHERE job_id=? AND state='ready' AND category IN ('model','results')",
                         lab.ids[40]), "The killed job published an incomplete result")
    log = lab.rows("SELECT e.text FROM event e JOIN event_job j ON e.id=j.event_id "
                   "WHERE j.job_id=? AND e.kind='memory'", lab.ids[40])
    require(any("Too large" in row["text"] for row in log), "Missing engine stop decision")
    shown = lab.show(40)
    result = lab.h.ask("wait", lab.ids[40], code=1)
    remark = json.loads(view)["detail"]["facts"]["remark"]
    require(remark["tone"] == "bad" and lab.ids[40] in result["message"] and shown["machine"] == q, remark)
    require(f"comsolq show {lab.ids[40]} --log" in result["message"], "No next step in the failure message")
    for text in (remark["text"], shown["error"], result["message"]):
        require("9 GB" in text and "8 GB" in text, text)
    lab.trace("Confirmed engine termination and failure notice", notice=result["message"], records=log)
    lab.finish(41)
    require(lab.attempts(41)[0]["started_at"] >= ended["ended_at"], "Early reuse after memory kill")

    lab.submit(44)
    frozen = lab.ready(44)
    lab.until("First solve completed", lambda: lab.attempts(44)[0]["first_solve_mb"])
    sample = lab.q.home / f"sample-{frozen['pid']}"
    atomic(sample, "near-cap")
    lab.until("Commit warning", lambda: lab.attempts(44)[0]["commit_cap_mb"] == 5120)
    require(not lab.attempts(44)[0]["frozen_at"], "Commit alone froze a run")
    atomic(sample, "request")
    lab.until("RAM overrun", lambda: lab.attempts(44)[0]["peak_memory_mb"] >= 9216)
    require(not lab.attempts(44)[0]["frozen_at"], "A booking alone froze a run")
    pressure = lab.q.home / "pressure"
    atomic(pressure, "freeze")
    lab.until("Freeze confirmation", lambda: lab.attempts(44)[0]["frozen_at"])
    lab.release(39)
    lab.finish(39)
    pressure.unlink()
    sample.unlink()
    lab.until("Thaw confirmation", lambda: lab.attempts(44)[0]["frozen_at"] is None)
    require(identity(lab.attempts(44)[0]) == identity(frozen), "Frozen task was restarted")
    lab.release(44)
    lab.finish(44)
    require(lab.attempts(44)[0]["frozen_s"] > 0, "Missing freeze interval")

    lab.q.ask("machine", h, "--memory", "16", "--pause")
    lab.submit(42)
    small = lab.ready(42)
    require(small["machine_id"] == q, small)
    atomic(pressure, "stop")
    atomic(lab.q.home / f"sample-{small['pid']}", "request")
    lab.until("Requeue on larger host", lambda: lab.attempts(42)[0]["requeued_why"] == "no room")
    pressure.unlink()
    (lab.q.home / f"sample-{small['pid']}").unlink()
    lab.q.ask("machine", h, "--resume")
    large = lab.ready(42, 2)
    require(large["machine_id"] == h and large["memory_mb"] >= 9 * 1024, large)
    lab.release(42)
    lab.finish(42)

    lab.submit(43)
    # Compare launch bookings across the bounded retry.
    for number, mb in [(1, 4096), (2, 6144)]:
        fresh = lab.ready(43, number)
        require(fresh["memory_mb"] == mb, fresh)
        lab.trace(f"43.{number} initial booking", memoryMB=fresh["memory_mb"])
        (lab.q.home / f"retry-{fresh['pid']}").touch()
    lab.finish(43)
    first, _ = lab.attempts(43)
    require(first["first_solve_mb"] and first["requeued_why"] == "out of memory", first)
    require("out of memory" in lab.show(43)["error"].lower(), "Missing OOM reason")
    lab.q.ask("machine", q, "--memory", "16")
    lab.restart()
    require(lab.show(40)["error"] == shown["error"], "Memory evidence changed after restart")


def errors(lab):
    for n in (45, 46):
        lab.submit(n)
        lab.finish(n)
    require(lab.attempts(45)[0]["exit_code"] == 0 and "ALL DONE" in lab.show(45)["error"], lab.job(45))
    require("empty" in json.dumps(lab.show(46)).lower(), lab.job(46))
    for n in (47, 48):
        lab.submit(n)
        lab.ready(n)
    lab.h.ask("stop", lab.ids[47], "--note", "Keep solved steps")
    lab.finish(47)
    require(lab.show(47)["note"] == "Keep solved steps", lab.show(47))
    lab.h.ask("fetch", lab.ids[47], "model", "--to", "partial", code=3)
    require("partial.mph" in lab.h.files("partial"), "Missing partial model")
    require(lab.job(48)["state"] == "running", "Unrelated job was stopped")
    lab.q.ask("stop", lab.ids[48], "--kill")
    lab.finish(48)
    require(not lab.rows("SELECT * FROM file WHERE job_id=? AND category IN ('model','results') AND state='ready'",
                         lab.ids[48]), "Forced stop kept outputs")
