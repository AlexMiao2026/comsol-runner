"""Builds the database from schema.sql, fills it with years of work and tries it out.

Checks that wrong data is refused, that the engine's queries never read a whole table (except one
that it needs only when it starts), that a cleaning can be undone, and that killing the engine while
it writes loses nothing. A failure of one of these ends with an exit code other than 0.

Also shows how long queries and writes take, on lines that start with "Timing". The last line says
whether a repeated query was over its budget. That does not change the exit code.

    py -3 check.py
"""
import contextlib
import json
import random
import re
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SCHEMA = Path(__file__).with_name("schema.sql").read_text(encoding="utf-8")
JOBS, WAITING, STEPS = 12_000, 200, 40
SECOND, MINUTE, HOUR, DAY = 1000, 60_000, 3_600_000, 86_400_000
NOW = 1_797_900_000_000
SAMPLES, LIMIT_MS = 15, 50  # LIMIT_MS is the budget for every sample of a repeated query


def connect(path, synchronous="FULL"):
    db = sqlite3.connect(path, isolation_level=None)
    db.executescript(f"PRAGMA journal_mode = WAL; PRAGMA synchronous = {synchronous}; PRAGMA foreign_keys = ON;")
    return db


def add_job(db, number, folder=None, **changes):
    """One submission with one job. `changes` replace columns of the job."""
    db.execute("INSERT INTO submission (id, name, project, agent, session, machine_id, folder, submitted_at) VALUES (?, 'Test', 'demo', 'Codex', 'session-1', 'win', ?, ?)",
               (number, folder or f"D:/comsol-jobs/J{number}", NOW))
    for name in ("A.java", "plate.mphbin"):
        add_file(db, number, "original", name, source="D:/demo/" + name)
    return add_run(db, number, **changes)


def add_run(db, number, **changes):
    row = dict(id=f"J{number}", submission_id=number, run=0, name="Test", script="A.java", kind="sweep", gpu_able=1, params="{}", setup="s",
               fingerprint=f"f{number}", place=number)
    row.update(changes)
    db.execute(f"INSERT INTO job ({', '.join(row)}) VALUES ({', '.join('?' * len(row))})", list(row.values()))
    return row["id"]


def add_file(db, number, category, path, job=None, source=None, state="ready", size=5000, checksum="abc"):
    db.execute("INSERT INTO file (submission_id, category, path, job_id, source, state, bytes, sha256) VALUES (?, ?, ?, ?, ?, ?, ?, ?)", (number, category, path, job, source, state, size, checksum))


def open_attempt(db, job, number, machine="win", gpu=0, purpose="solve"):
    db.execute("INSERT INTO attempt (job_id, number, purpose, machine_id, why, cores, memory_mb, memory_from, gpu, started_at) VALUES (?, ?, ?, ?, 'test', 8, 8000, 'test', ?, ?)",
               (job, number, purpose, machine, gpu, NOW))


def start(db, job, number=1, machine="win", gpu=0):
    open_attempt(db, job, number, machine, gpu)
    db.execute("UPDATE job SET state = 'running' WHERE id = ?", (job,))


def finish(db, job, state="done"):
    db.execute("UPDATE attempt SET ended_at = ? WHERE job_id = ? AND ended_at IS NULL", (NOW + 1, job))
    db.execute("UPDATE job SET state = ?, ended_at = ?, error_title = ? WHERE id = ?", (state, NOW + 1, "why" if state == "failed" else None, job))


def requeue(db, job, why):
    db.execute("UPDATE attempt SET ended_at = ?, requeued_why = ? WHERE job_id = ? AND ended_at IS NULL", (NOW + 1, why, job))
    db.execute("UPDATE job SET state = 'waiting' WHERE id = ?", (job,))


def tell(db, number, kind="ended"):
    db.execute("INSERT INTO message (submission_id, kind, text, created_at) VALUES (?, ?, 'test', ?)", (number, kind, NOW))


def machines(db):
    add_machine(db, id="win", name="Windows", address=None, cores=24, gpu_name="RTX 4090", gpu_memory_mb=24564)
    add_machine(db, id="mac", name="Mac", address="mac", cores=18, core_limit=12)


def add_machine(db, **values):
    row = dict(comsol_path="/comsol64", job_folder="/comsol-jobs", system="any", chip="any", memory_mb=65536, core_limit=values["cores"], memory_limit_mb=36864, seen_at=NOW)
    row.update(values)
    db.execute(f"INSERT INTO machine ({', '.join(row)}) VALUES ({', '.join('?' * len(row))})", list(row.values()))


# ------------------------------------------------------------------ rules

def check_rules():
    db = connect(":memory:")
    db.executescript(SCHEMA)
    machines(db)
    for number in range(1, 10):
        add_job(db, number)
    start(db, "J1", gpu=1)
    start(db, "J2"); finish(db, "J2")
    start(db, "J3"); finish(db, "J3", "stopped")
    tell(db, 2)
    open_attempt(db, "J7", 1, purpose="size")
    db.execute("INSERT INTO warning (attempt_id, code, title, advice, raised_at) SELECT id, 'quiet', 'May be stuck.', 'Read the log.', ? FROM attempt WHERE job_id = 'J1'", (NOW,))
    for number in (1, 2):
        add_file(db, number, "model", "partial.mph", f"J{number}")
        add_file(db, number, "other", "status.txt", f"J{number}", size=0, checksum=None)
    clean = "UPDATE file SET state = 'deleted', deleted_at = ?, deleted_by = ? WHERE submission_id = ? AND category = ?"

    refused = {
        "a second job on the GPU": lambda: start(db, "J4", gpu=1),
        "a second start while the first runs": lambda: start(db, "J1", number=2),
        "the same work queued twice": lambda: add_job(db, 20, fingerprint="f2"),
        "an ended job set back to running": lambda: db.execute("UPDATE job SET state = 'running', ended_at = NULL WHERE id = 'J2'"),
        "a job stopped while it ran, back in the queue": lambda: db.execute("UPDATE job SET state = 'waiting', ended_at = NULL WHERE id = 'J3'"),
        "a failure without a reason": lambda: db.execute("UPDATE job SET state = 'failed', ended_at = 1 WHERE id = 'J1'"),
        "an end without a time": lambda: db.execute("UPDATE job SET state = 'stopped' WHERE id = 'J5'"),
        "an empty result called ready": lambda: add_file(db, 1, "results", "a.csv", "J1", size=0),
        "a result without a checksum": lambda: add_file(db, 1, "results", "a.csv", "J1", checksum=None),
        "a sixth kind of files": lambda: add_file(db, 1, "pictures", "a.png", "J1"),
        "an original file of a single run": lambda: add_file(db, 1, "original", "b.java", "J1", source="D:/demo/b.java"),
        "an original file from nowhere": lambda: add_file(db, 1, "original", "b.java"),
        "files deleted by nobody": lambda: db.execute(clean, (1, None, 2, "model")),
        "files deleted while the job runs": lambda: db.execute(clean, (1, "owner", 1, "model")),
        "original files deleted while a job waits for them": lambda: db.execute(clean, (1, "owner", 5, "original")),
        "two jobs in one folder": lambda: add_job(db, 22, folder="D:/comsol-jobs/J1"),
        "a second computer without an address": lambda: add_machine(db, id="lab", name="Lab PC", address=None, cores=32),
        "two computers with one name": lambda: add_machine(db, id="lab", name="Mac", address="lab", cores=32),
        "this computer removed": lambda: db.execute("UPDATE machine SET removed_at = 1 WHERE id = 'win'"),
        "a limit above the machine's cores": lambda: db.execute("UPDATE machine SET core_limit = 25 WHERE id = 'win'"),
        "a pause by nobody": lambda: db.execute("UPDATE machine SET paused_by = '' WHERE id = 'win'"),
        "parameters that are not JSON": lambda: add_job(db, 21, params="gap=0.6"),
        "the GPU for a script that cannot use it": lambda: add_job(db, 23, gpu_able=0, asked_gpu=1),
        "an unknown machine": lambda: db.execute("UPDATE job SET asked_machine = 'linux' WHERE id = 'J5'"),
        "text in a number column": lambda: db.execute("UPDATE job SET asked_cores = 'eight' WHERE id = 'J5'"),
        "a job that starts while it is measured": lambda: start(db, "J7", number=2),
        "a running job held back": lambda: db.execute("UPDATE job SET paused_by = 'owner' WHERE id = 'J1'"),
        "a held job that starts": lambda: (db.execute("UPDATE job SET paused_by = 'engine' WHERE id = 'J4'"), start(db, "J4")),
        "a second message about the same end": lambda: tell(db, 2),
        "a warning told before it was raised": lambda: db.execute("UPDATE warning SET told_at = ?", (NOW - 1,)),
        "a message read before it was sent": lambda: db.execute("UPDATE message SET read_at = 1 WHERE submission_id = 2"),
        "less memory at most than booked": lambda: db.execute("UPDATE attempt SET memory_most_mb = 4000 WHERE job_id = 'J1'"),
        "back in the queue without an end": lambda: db.execute("UPDATE attempt SET requeued_why = 'no room' WHERE job_id = 'J1'"),
    }
    for name, attempt in refused.items():
        db.execute("SAVEPOINT try")
        try:
            attempt()
        except sqlite3.IntegrityError:
            pass
        else:
            sys.exit(f"Accepted, but must be refused: {name}")
        finally:
            db.execute("ROLLBACK TO try")

    db.execute("UPDATE job SET state = 'stopped', ended_at = 1 WHERE id = 'J5'")     # removed from the queue
    db.execute("UPDATE job SET state = 'waiting', ended_at = NULL WHERE id = 'J5'")  # and undone
    start(db, "J6"); finish(db, "J6", "failed")
    add_job(db, 30, fingerprint="f6")                                                # same work after a failure
    db.execute("UPDATE job SET latest = 0 WHERE id = 'J2'")
    add_job(db, 31, fingerprint="f2", again_of="J2")                                 # run again on purpose
    db.execute("UPDATE warning SET told_at = ?", (NOW,))                             # nothing else was running
    tell(db, 1, "warning")
    requeue(db, "J1", "restart")                                                     # the machine restarted
    start(db, "J1", number=2, gpu=1)
    start(db, "J9")                                                                  # its solver asked for more than was free
    db.execute("UPDATE attempt SET request_mb = 19000 WHERE job_id = 'J9'")
    requeue(db, "J9", "no room")
    start(db, "J9", number=2); finish(db, "J9")
    db.execute(clean, (5, "owner", 2, "model"))                                      # cleaned after the end,
    db.execute(UNDO_CLEANING, (2, 5))                                                # brought back,
    db.execute(clean, (6, "owner", 2, "original"))                                   # and cleaned again
    add_machine(db, id="lab-pc", name="Lab PC", address="lab", cores=32)             # a third computer
    db.execute("UPDATE machine SET removed_at = 1 WHERE id = 'lab-pc'")
    db.execute("UPDATE attempt SET ended_at = ? WHERE job_id = 'J7'", (NOW + 1,))    # measured, still waiting
    db.execute("UPDATE job SET unknowns = 285840, elements = 68651 WHERE id = 'J7'")
    start(db, "J7", number=2)                                                        # and then solved
    db.execute("UPDATE job SET state = 'stopped', ended_at = 1 WHERE id = 'J8'")     # removed, its agent told,
    tell(db, 8)
    db.execute("UPDATE message SET withdrawn_at = 1 WHERE submission_id = 8")        # taken back,
    db.execute("UPDATE job SET state = 'waiting', ended_at = NULL WHERE id = 'J8'")
    start(db, "J8"); finish(db, "J8"); tell(db, 8)                                   # and told again at the real end
    add_job(db, 40, id="J40.1", run=1)                                               # a batch of a script
    add_run(db, 40, id="J40.2", run=2, script="plate.mph", study="std1", kind="eigen", gpu_able=0, fingerprint="f40b")  # and a model file
    db.execute("UPDATE job SET state='failed', ended_at=?, error_title='Too large for every computer.' WHERE id='J40.2'", (NOW,))
    print(f"Rules: {len(refused)} kinds of wrong data refused, 16 allowed changes accepted.")


# ------------------------------------------------------------------ years of work

def fill(db):
    random.seed(1)
    db.executescript(SCHEMA)
    db.execute("BEGIN")
    machines(db)
    submissions, jobs, attempts, steps, files, events, about, warnings, messages = [], [], [], [], [], [], [], [], []
    outputs = {"a.csv": "results", "metrics.json": "results", "field.png": "results", "comsol.log": "logs", "runner.log": "logs", "usage.csv": "logs", "status.txt": "other"}
    number = 0
    while len(jobs) < JOBS + WAITING:
        number += 1
        runs = random.choice([1, 1, 1, 1, 12, 30])
        different = runs if random.random() < 0.3 else 1  # a batch of several files, or of one file with several values
        scripts = [f"Model{(number + i) % 300}.java" for i in range(different)]
        kinds = {script: random.choice(["sweep", "eigen", "load"]) for script in scripts}
        submissions.append((number, f"Study {number}", f"project-{number % 9}", "Claude Code", f"session-{number // 4}", "end", "win", f"D:/comsol-jobs/J{number}", NOW - 1))
        unknowns = int(10 ** random.uniform(4, 6.3))
        files += [(number, "original", name, None, f"D:/project-{number % 9}/{name}", "ready", 20_000, "abc", None) for name in (*scripts, "plate.mphbin")]
        events.append((len(events) + 1, NOW - (JOBS - len(jobs)) * 9 * MINUTE - HOUR, "Claude Code", "submitted", f"Claude Code submitted J{number}."))
        handed_in = len(events)
        for run in range(1, runs + 1):
            job = f"J{number}" + (f".{run}" if runs > 1 else "")
            about.append((handed_in, job))
            within = f"{job}/" if runs > 1 else ""
            waiting = len(jobs) >= JOBS
            ended = NOW - (JOBS - len(jobs)) * 9 * MINUTE
            state = "waiting" if waiting else random.choice(["done"] * 8 + ["failed", "stopped"])
            script = scripts[run % different]
            jobs.append((job, number, run if runs > 1 else 0, f"Gap {run}", script, kinds[script], 1, json.dumps({"gap": run}), f"project-{number % 9}/{script} gap={run}",
                         f"hash-{job}", state, random.choice([1, 2, 2, 3]), len(jobs), None if waiting else ended, "why" if state == "failed" else None, unknowns // 4, unknowns))
            if waiting:
                files += [(number, category, within + name, job, None, "expected", None, None, None) for name, category in outputs.items() if category == "results"]
                continue
            fetched = ended + MINUTE if len(jobs) % 5 else None
            files += [(number, category, within + name, job, None, "ready", 1000, "abc", fetched if category == "results" else None) for name, category in outputs.items()]
            if len(jobs) % 10 == 0:
                files.append((number, "model", within + "Model-result_store.mph", job, None, "ready", 400_000_000, "abc", None))
            machine = random.choice(["win", "mac"])
            gpu, asked = int(machine == "win"), 5800 if machine == "win" else None
            starts = 2 if len(jobs) % 25 == 0 else 1  # the first one did not fit, and lost a minute
            if starts == 2:
                attempts.append((len(attempts) + 1, job, 1, machine, "free first", 8, 4000, "from the standard cases", gpu, ended - 9 * MINUTE, 0, 40, asked, None, 1500, 2000, ended - 8 * MINUTE, "no room"))
            attempt = len(attempts) + 1
            attempts.append((attempt, job, starts, machine, "free first", 8, 8000, "from what its solver asked for", gpu, ended - 6 * MINUTE, 40, 40, asked, 5500, 5000, 6000, ended, None))
            steps += [(attempt, i, ended - (STEPS - i) * 8 * SECOND, 8.0, 3) for i in range(1, STEPS + 1)]
            for kind in ("started", "stage", "ended"):
                events.append((len(events) + 1, ended, "engine", kind, f"{job} {kind}."))
                about.append((len(events), job))
            if attempt % 10 == 0:
                warnings.append((attempt, "slow", "Takes 1.8 times as long as usual.", "Look for other programs.", ended - 60_000, ended))
        if not waiting:
            messages.append((number, "ended", f"J{number} has ended.", ended, "woken", ended, None if number % 40 == 0 else ended))
    db.executemany("INSERT INTO submission (id, name, project, agent, session, tell, machine_id, folder, submitted_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)", submissions)
    db.executemany("INSERT INTO job (id, submission_id, run, name, script, kind, gpu_able, params, setup, fingerprint, state, priority, place, ended_at, error_title, elements, unknowns) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", jobs)
    db.executemany("INSERT INTO attempt (id, job_id, number, machine_id, why, cores, memory_mb, memory_from, gpu, started_at, steps_done, steps_total, request_mb, first_solve_mb, peak_memory_mb, peak_reserved_mb, ended_at, requeued_why) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", attempts)
    db.executemany("INSERT INTO message (submission_id, kind, text, created_at, way, sent_at, read_at) VALUES (?, ?, ?, ?, ?, ?, ?)", messages)
    db.executemany("INSERT INTO step VALUES (?, ?, ?, ?, ?)", steps)
    db.executemany("INSERT INTO file (submission_id, category, path, job_id, source, state, bytes, sha256, fetched_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)", files)
    db.executemany("INSERT INTO event (id, time, who, kind, text) VALUES (?, ?, ?, ?, ?)", events)
    db.executemany("INSERT INTO event_job VALUES (?, ?)", about)
    db.executemany("INSERT INTO warning (attempt_id, code, title, advice, raised_at, cleared_at) VALUES (?, ?, ?, ?, ?, ?)", warnings)
    db.execute("COMMIT")
    for i, (job,) in enumerate(db.execute("SELECT id FROM job WHERE state = 'waiting' ORDER BY priority, place LIMIT 5").fetchall()):
        start(db, job, gpu=int(i == 0))
        db.execute("INSERT INTO warning (attempt_id, code, title, advice, raised_at) SELECT id, 'slow', 'Takes 1.8 times as long as usual.', 'Look for other programs.', ? FROM attempt WHERE job_id = ?", (NOW, job))
    db.execute("ANALYZE")


AT_START = "Size of every folder by category, read once when the engine starts"
UNDO_CLEANING = "UPDATE file SET state = CASE WHEN problem IS NULL THEN 'ready' ELSE 'bad' END, deleted_at = NULL, deleted_by = NULL WHERE submission_id = ? AND deleted_at = ?"
QUERIES = {
    "Queue in order": ("""SELECT j.id, j.priority, j.place, j.setup, j.asked_machine, j.asked_cores, j.asked_memory_mb, j.asked_gpu, j.unknowns, j.paused_by, j.kind, j.gpu_able
        FROM job j WHERE j.state = 'waiting' ORDER BY j.priority, j.place""", ()),
    "What runs now": ("SELECT * FROM attempt a JOIN job j ON j.id = a.job_id WHERE a.ended_at IS NULL", ()),
    "Earlier runs of a setup": ("""SELECT a.machine_id, a.gpu, a.cores, a.ended_at - a.started_at, a.peak_memory_mb, a.peak_reserved_mb FROM job j JOIN attempt a ON a.job_id = j.id
        WHERE j.setup = ? AND j.state = 'done' AND a.purpose = 'solve' AND a.requeued_why IS NULL ORDER BY a.ended_at DESC LIMIT 20""", ("project-5/Model5.java gap=1",)),
    "Finished runs of a batch": ("""SELECT a.machine_id, a.gpu, a.cores, a.ended_at - a.started_at, a.peak_memory_mb, a.peak_reserved_mb FROM job j JOIN attempt a ON a.job_id = j.id
        WHERE j.submission_id = ? AND j.state = 'done' AND a.purpose = 'solve' AND a.requeued_why IS NULL""", (9,)),
    "The same script with another size": ("""SELECT j.unknowns, a.request_mb, a.peak_memory_mb, a.peak_reserved_mb FROM submission s JOIN job j ON j.submission_id = s.id JOIN attempt a ON a.job_id = j.id
        WHERE s.project = ? AND j.script = ? AND a.machine_id = 'win' AND a.gpu = 1 AND (a.request_mb IS NOT NULL OR a.first_solve_mb IS NOT NULL) ORDER BY a.id DESC LIMIT 20""", ("project-5", "Model5.java")),
    "Most memory of models of similar size and kind": ("""SELECT max(a.request_mb), max(a.peak_memory_mb), max(a.peak_reserved_mb), count(*) FROM job j JOIN attempt a ON a.job_id = j.id
        WHERE j.unknowns BETWEEN ? AND ? AND j.kind = 'eigen' AND a.machine_id = 'win' AND a.gpu = 1 AND (a.request_mb IS NOT NULL OR a.first_solve_mb IS NOT NULL)""", (190_000, 430_000)),
    "What the solver of this same work asked for": ("""SELECT a.machine_id, a.gpu, max(a.request_mb) FROM submission s JOIN job j ON j.submission_id = s.id JOIN attempt a ON a.job_id = j.id
        WHERE s.project = ? AND j.fingerprint = ? AND a.request_mb IS NOT NULL GROUP BY a.machine_id, a.gpu""", ("{project}", "hash-{job}")),
    "What of a submission is open, to see whether its agent has to be told": ("""SELECT j.id, j.state, j.paused_by, j.question_at, w.code, w.told_at FROM job j
        LEFT JOIN attempt a ON a.job_id = j.id AND a.ended_at IS NULL LEFT JOIN warning w ON w.attempt_id = a.id AND w.cleared_at IS NULL
        WHERE j.submission_id = ? AND j.ended_at IS NULL""", ("{batch}",)),
    "Messages that were not read": ("""SELECT m.id, s.agent, s.session, s.machine_id, m.text FROM message m JOIN submission s ON s.id = m.submission_id
        WHERE m.read_at IS NULL AND m.withdrawn_at IS NULL ORDER BY m.id""", ()),
    "Was this work done before": ("SELECT id, state FROM job WHERE fingerprint = ? AND latest = 1 AND state NOT IN ('failed', 'stopped')", ("hash-{job}",)),
    "Last 500 ended jobs": ("""SELECT j.id, j.submission_id, j.name, j.state, j.ended_at, s.project FROM job j JOIN submission s ON s.id = j.submission_id
        WHERE j.ended_at IS NOT NULL ORDER BY j.ended_at DESC LIMIT 500""", ()),
    "Search all ended jobs, no match": ("""SELECT j.id FROM job j JOIN submission s ON s.id = j.submission_id
        WHERE j.ended_at IS NOT NULL AND (j.name LIKE ?1 OR s.name LIKE ?1 OR s.agent LIKE ?1) ORDER BY j.ended_at DESC LIMIT 50""", ("%nothing%",)),
    "Last 3 ends on a machine": ("""SELECT s.project, j.script, j.state FROM attempt a JOIN job j ON j.id = a.job_id JOIN submission s ON s.id = j.submission_id
        WHERE a.machine_id = 'win' AND a.ended_at IS NOT NULL ORDER BY a.ended_at DESC LIMIT 3""", ()),
    "Open warnings": ("SELECT a.job_id, w.code, w.title FROM attempt a JOIN warning w ON w.attempt_id = a.id WHERE a.ended_at IS NULL AND w.cleared_at IS NULL", ()),
    "Last 40 steps of a job": ("SELECT number, seconds, iterations FROM step WHERE attempt_id = ? ORDER BY number DESC LIMIT 40", (5000,)),
    "Files in a folder": ("SELECT category, path, job_id, state, bytes, problem, fetched_at, deleted_at, deleted_by FROM file WHERE submission_id = ?", ("{batch}",)),
    AT_START: ("""SELECT submission_id, category, count(*), sum(bytes), count(*) - count(fetched_at) FROM file WHERE state IN ('ready', 'bad') GROUP BY submission_id, category""", ()),
    "What cleaning a project would delete": ("""SELECT f.submission_id, f.path, f.bytes, f.fetched_at FROM submission s JOIN file f ON f.submission_id = s.id
        WHERE s.project = ? AND f.category = 'results' AND f.state IN ('ready', 'bad') AND NOT EXISTS (SELECT 1 FROM job WHERE submission_id = s.id AND ended_at IS NULL)""", ("project-5",)),
    "History of a job": ("SELECT e.id, e.time, e.who, e.kind, e.text, e.command FROM event_job a JOIN event e ON e.id = a.event_id WHERE a.job_id = ? AND a.event_id > ? ORDER BY a.event_id", ("{job}", 0)),
}


def timed(action, times):
    seconds = []
    for _ in range(times):
        begin = time.perf_counter()
        action()
        seconds.append(time.perf_counter() - begin)
    return statistics.median(seconds) * 1000, max(seconds) * 1000


def check_queries(db):
    """Checks every query plan, then times the queries. Returns the repeated ones over the budget."""
    counts = {t: db.execute(f"SELECT count(*) FROM {t}").fetchone()[0] for t in ("submission", "job", "step", "file", "event")}
    print("Rows:", ", ".join(f"{n:,} {t}" for t, n in counts.items()))
    partial = {name for name, sql in db.execute("SELECT name, sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL") if " WHERE " in sql}
    job, project = db.execute("SELECT j.id, s.project FROM job j JOIN submission s ON s.id = j.submission_id JOIN attempt a ON a.job_id = j.id WHERE j.state = 'done' AND a.machine_id = 'win' ORDER BY j.ended_at LIMIT 1").fetchone()
    batch = db.execute("SELECT submission_id FROM job WHERE state = 'waiting' GROUP BY submission_id ORDER BY count(*) DESC LIMIT 1").fetchone()[0]
    queries = {}
    for name, (sql, values) in QUERIES.items():
        values = [v.replace("{job}", job).replace("{project}", project).replace("{batch}", str(batch)) if isinstance(v, str) else v for v in values]
        plan = [row[3] for row in db.execute("EXPLAIN QUERY PLAN " + sql, values)]
        for line in plan:
            index = re.search(r"USING (?:COVERING )?INDEX (\w+)", line)
            if name != AT_START and line.startswith("SCAN") and not (index and index.group(1) in partial):
                sys.exit(f"{name} reads a whole table: {line}")
        queries[name] = sql, values
    print(f"Query plans: {len(queries)} checked, no repeated query reads a whole table.")
    over_limit = []
    print(f"Timing, queries ({SAMPLES} samples each), median and longest in ms:")
    for name, (sql, values) in queries.items():
        median, longest = timed(lambda: db.execute(sql, values).fetchall(), SAMPLES)
        kind = "startup" if name == AT_START else "repeated"
        print(f"  {median:7.2f}  {longest:7.2f}  [{kind}] {name}, {len(db.execute(sql, values).fetchall())} rows")
        if name != AT_START and longest > LIMIT_MS:
            over_limit.append(f"{name} ({longest:.2f} ms)")
    return over_limit


# ------------------------------------------------------------------ writes

def in_transaction(db, *statements):
    db.execute("BEGIN IMMEDIATE")
    for sql, values in statements:
        db.execute(sql, values)
    db.execute("COMMIT")


def check_writes(path):
    db = connect(path)
    for number, synchronous in enumerate(("NORMAL", "FULL")):
        db.execute(f"PRAGMA synchronous = {synchronous}")
        job = add_job(db, 900_000 + number)
        start(db, job)
        attempt = db.execute("SELECT id FROM attempt WHERE job_id = ?", (job,)).fetchone()[0]
        numbers = iter(range(1, 10_000))

        def step():
            n = next(numbers)
            in_transaction(db, ("INSERT INTO step VALUES (?, ?, ?, 8.0, 3)", (attempt, n, NOW)),
                           ("UPDATE attempt SET steps_done = ?, percent = 50 WHERE id = ?", (n, attempt)))
        median, worst = timed(step, 300)
        print(f"Timing, save one solved step, {synchronous}: median {median:.2f} ms, longest {worst:.1f} ms")
        finish(db, job)

    waiting = [row[0] for row in db.execute("SELECT id FROM job WHERE state = 'waiting' AND priority = 2 ORDER BY place")]
    order = lambda: [row[0] for row in db.execute("SELECT id FROM job WHERE state = 'waiting' AND priority = 2 ORDER BY place")]
    moved, target = waiting[-1], waiting[0]
    place = db.execute("SELECT place FROM job WHERE id = ?", (target,)).fetchone()[0]
    median, _ = timed(lambda: in_transaction(db, ("UPDATE job SET place = place + 1 WHERE state = 'waiting' AND priority = 2 AND place >= ?", (place,)),
                                             ("UPDATE job SET place = ? WHERE id = ?", (place, moved))), 1)
    assert order() == [moved] + waiting[:-1], "Moving a job changed the order of others"
    print(f"Order: a job moved to the front of {len(waiting)}, the others kept their order.")
    print(f"Timing, that move: {median:.1f} ms")

    kept = lambda: db.execute("SELECT count(*), sum(bytes) FROM file WHERE state IN ('ready', 'bad')").fetchone()
    folders = [row[0] for row in db.execute("SELECT id FROM submission s WHERE NOT EXISTS (SELECT 1 FROM job WHERE submission_id = s.id AND ended_at IS NULL) ORDER BY id DESC LIMIT 50")]
    before = kept()
    delete = "UPDATE file SET state = 'deleted', deleted_at = 5, deleted_by = 'owner' WHERE submission_id = ? AND category IN ('model', 'results') AND state IN ('ready', 'bad')"
    median, _ = timed(lambda: in_transaction(db, *((delete, (folder,)) for folder in folders)), 1)
    gone = before[0] - kept()[0]
    back, _ = timed(lambda: in_transaction(db, *((UNDO_CLEANING, (folder, 5)) for folder in folders)), 1)
    assert gone > 0 and kept() == before, "Undoing a cleaning did not bring everything back"
    print(f"Cleanup undo: {gone:,} files deleted, all brought back.")
    print(f"Timing, clean 2 categories of 50 folders: {median:.0f} ms, undo: {back:.0f} ms")

    copy = Path(path).with_name("copy.db")
    median, _ = timed(lambda: db.execute("VACUUM INTO ?", (str(copy),)), 1)
    print(f"Timing, backup: {median / 1000:.1f} s, {copy.stat().st_size / 1e6:.0f} MB")
    db.close()


# ------------------------------------------------------------------ killed while writing

def write_until_killed(path):
    db = connect(path)
    attempt = db.execute("SELECT id FROM attempt WHERE job_id = 'J990000'").fetchone()[0]
    for n in range(1, 1_000_000):
        in_transaction(db, ("INSERT INTO step VALUES (?, ?, ?, 8.0, 3)", (attempt, n, NOW)), ("UPDATE attempt SET steps_done = ? WHERE id = ?", (n, attempt)))
        print(n, flush=True)


def check_kill(path):
    db = connect(path)
    start(db, add_job(db, 990_000))
    db.close()
    for round_ in range(3):
        writer = subprocess.Popen([sys.executable, __file__, "--write", path], stdout=subprocess.PIPE, text=True)
        confirmed = 0
        until = time.time() + 1
        while time.time() < until:
            confirmed = int(writer.stdout.readline())
        writer.kill()
        rest = writer.stdout.read().split()
        writer.wait()
        confirmed = int(rest[-1]) if rest else confirmed
        db = connect(path)
        saved, counted = db.execute("SELECT a.steps_done, (SELECT count(*) FROM step WHERE attempt_id = a.id) FROM attempt a WHERE job_id = 'J990000'").fetchone()
        assert db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
        assert saved == counted >= confirmed, (saved, counted, confirmed)
        print(f"Interrupted writes: killed after {confirmed} confirmed writes, {saved} saved. Integrity: ok.")
        db.execute("DELETE FROM step WHERE attempt_id = (SELECT id FROM attempt WHERE job_id = 'J990000')")
        db.close()


if __name__ == "__main__":
    if sys.argv[1:2] == ["--write"]:
        sys.exit(write_until_killed(sys.argv[2]))
    import argparse
    argparse.ArgumentParser(description=__doc__).parse_args()
    sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools"))
    from builder.direct import standalone
    with standalone("database") as history, tempfile.TemporaryDirectory() as folder:
        check_rules()
        file = str(Path(folder) / "runner.db")
        with contextlib.closing(connect(file, "OFF")) as database:
            fill(database)
            over_limit = check_queries(database)
        check_writes(file)
        check_kill(file)
        print("Functional: passed (rules, query plans, order, cleanup undo, interrupted writes, integrity).")
        if over_limit:
            print(f"Timing: over budget. Repeated queries with a sample over {LIMIT_MS} ms: {', '.join(over_limit)}.")
        else:
            print(f"Timing: within budget. No sample of a repeated query was over {LIMIT_MS} ms.")
        if history:  # a run that passed must not read as one that met the budget
            history.update(results={"queriesOverBudget": len(over_limit)})
