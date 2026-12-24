"""Check the completed run against the independent workload contract."""
import json
import math
from collections import Counter
from pathlib import Path

from .catalog import BY_TAG, PRIORITY
from .node import atomic, digest, require


def capacity(attempts, core_limits):
    for machine in {row["machine_id"] for row in attempts}:
        slots = [row for row in attempts if row["machine_id"] == machine]
        for at in sorted({row["started_at"] for row in slots}):
            active = [row for row in slots if row["started_at"] <= at < row["ended_at"]]
            require(sum(row["cores"] for row in active) <= core_limits[machine], f"Core overlap on {machine}: {active}")
            require(sum(row["gpu"] for row in active) <= 1, f"GPU overlap on {machine}: {active}")


def outputs(lab, job, key, submission):
    rows = lab.rows("SELECT path,sha256,bytes FROM file WHERE category='results' AND state='ready' AND job_id=?", key)
    expected = {19: {"field.png"}, 20: {"tip.csv"}}.get(job.tag, {"tip.csv", "field.png"})
    real = lab.options.mode == "solver"
    if real:
        if job.tag <= 10 or job.tag == 15:
            expected = {"response.csv"}
        elif job.tag == 14:
            expected = {"tbl1.csv", "field.png"}
        elif job.tag == 27:
            expected.add("blocks.csv")
    require({Path(r["path"]).name for r in rows} == expected, (job, rows))
    for row in rows:
        file = Path(submission["folder"]) / "results" / row["path"]
        require(file.resolve().is_relative_to(lab.q.home.resolve()), file)
        require(file.stat().st_size == row["bytes"] > 0 and digest(file) == row["sha256"], file)
        if file.suffix == ".csv":
            with file.open(encoding="utf-8-sig") as stream:
                lines = [line.strip() for line in stream if line.strip()]
            data = [line for line in lines if not line.startswith("%")]
            if job.tag == 27 and (not real or file.name == "blocks.csv"):
                require(len(data) == 100000 and data[-1] == "100000,1.05e-5", file)
            elif not real:
                header, count, stride = {
                    "load": ("% Load step, Displacement (m)", 6 if job.tag == 15 else 1, 1),
                    "eigen": ("% Mode, Frequency (Hz)", 6, 1),
                    "sweep": ("% Frequency (Hz), Tip displacement (m)", 32 if job.tag in (9, 10) else 8, 50),
                }[job.kind]
                require(lines and lines[0] == header, file)
                require(data == [f"{i * stride},{job.tag * 1000 + i * 11}" for i in range(1, count + 1)], file)
            elif job.tag == 15:
                values = [tuple(map(float, line.split(","))) for line in data]
                require([n for n, _ in values] == list(range(1, 7)), file)
                require(all(math.isfinite(v) and v > 0 and math.isclose(v, n * values[0][1], rel_tol=1e-6)
                            for n, v in values), file)
            elif job.tag <= 10:
                count = {"load": 1, "eigen": 6, "sweep": 12 + job.tag}[job.kind]
                require(len(data) == count, f"Wrong number of results in {file}")
                values = [float(line.split(",")[-1]) for line in data]
                require(all(math.isfinite(v) and v > 0 for v in values), file)
            else:
                require(any(line.strip() for line in data), file)
        else:
            require(file.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"), file)
    return {row["path"]: row["sha256"] for row in rows}


def fetch(lab, submission, node, expected):
    key = f"J{submission}"
    folder = f"results-{key}"
    node.ask("fetch", key, "results", "--to", folder)
    actual = node.files(folder)
    actual.pop("runs.csv", None)
    require(actual == expected, f"Fetched files differ for {key}: {actual} vs {expected}")


def settled(lab):
    lab.until("Final acknowledgements", lambda: not lab.rows("SELECT attempt_id FROM run_control"), 90)
    require(not lab.rows("PRAGMA foreign_key_check"), "Broken database links")
    require(lab.rows("PRAGMA integrity_check") == [{"integrity_check": "ok"}], "Damaged database")
    runs = lab.rows("SELECT * FROM attempt WHERE purpose='solve' ORDER BY id")
    require(all(r["ended_at"] and r["pid"] and r["pid_started_at"] and r["why"] for r in runs), runs)
    limits = {r["id"]: r["core_limit"] for r in lab.rows("SELECT id, core_limit FROM machine")}
    capacity(runs, limits)
    by_host = Counter(r["machine_id"] for r in runs)
    for role, node in lab.nodes.items():
        identities = [[r["pid"], r["pid_started_at"]] for r in runs if r["machine_id"] == lab.machines[role]]
        require(not node.living(identities), f"Solver still running on {role}")
    receipts = lab.h.receipts()
    require(len(receipts) == by_host["lab"] and all(v == ["receipt.json"] for v in receipts.values()), receipts)
    messages = lab.rows("SELECT s.id,count(m.id) AS n FROM submission s LEFT JOIN message m "
                        "ON m.submission_id=s.id AND m.kind='ended' GROUP BY s.id")
    require(all(m["n"] == 1 for m in messages), messages)
    atomic(lab.report / "timeline.json", json.dumps(lab.q.ask("timeline", "--slots"), indent=2))
    return runs


def verify(lab, selected):
    require(set(lab.ids) == set(selected), f"Missing or extra labels: {lab.ids}")
    require(len(lab.rows("SELECT id FROM job")) == len(selected) == len(set(lab.ids.values())), lab.ids)
    runs = settled(lab)
    require(len(runs) == sum(BY_TAG[n].attempts for n in selected), "Wrong number of attempts")
    for role, node in lab.nodes.items():
        inbox = node.ask("inbox", "--all")["data"]["messages"]
        atomic(lab.report / f"inbox-{role}.json", json.dumps(inbox, indent=2))
        expected = {lab.ids[n].split(".")[0] for n in selected if BY_TAG[n].source == role}
        received = [m["submission"] for m in inbox if m["kind"] == "ended" and m["own"]]
        require(Counter(received) == Counter(expected), f"Wrong end messages on {role}: {received}")
    summary, downloads = [], {}
    for n in sorted(selected):
        job, key, row = BY_TAG[n], lab.ids[n], lab.job(n)
        submission, = lab.rows("SELECT * FROM submission WHERE id=?", row["submission_id"])
        require(submission["machine_id"] == lab.machines[job.source], (job, submission))
        require(row["priority"] == PRIORITY.index(job.priority) and row["state"] == job.state, (job, row))
        require(row["kind"] == job.kind, f"Wrong study kind for {n}: {row}")
        require(row["asked_machine"] == (None if job.target == "*" else lab.machines[job.target]), row)
        attempts = lab.attempts(n)
        require([a["number"] for a in attempts] == list(range(1, job.attempts + 1)), attempts)
        for a in attempts:
            require(job.target == "*" or a["machine_id"] == lab.machines[job.target], (job, a))
            require(a["cores"] == job.cores and bool(a["gpu"]) == job.gpu, (job, a))
        for before, after in zip(attempts, attempts[1:]):
            require(before["ended_at"] <= after["started_at"], "Overlapping attempts")
        original = Path(submission["folder"]) / "original" / row["script"]
        require(digest(original) == lab.sources[n], f"Input changed for {key}")
        if job.state == "done":
            expected = downloads.setdefault(submission["id"], (job.source, {}))[1]
            expected.update(outputs(lab, job, key, submission))
        summary.append({"tag": n, "job": key, "state": row["state"], "attempts": len(attempts),
                        "source": job.source, "target": job.target, "priority": job.priority,
                        "actual": [r["machine_id"] for r in attempts], "reason": row["error_title"]})
    for submission, (role, files) in downloads.items():
        fetch(lab, submission, lab.nodes[role], files)
    if 1 in selected:
        batch = lab.ids[1].split(".")[0]
        clean = ("clean", batch, "results")
        planned = lab.q.ask(*clean, "--dry-run")["data"]["files"]
        count = 10 if lab.options.mode == "solver" else 20
        require(len(planned) == count, planned)
        removed = lab.q.ask(*clean)
        require(len(lab.rows("SELECT path FROM file WHERE state='deleted'")) == count, "Wrong clean scope")
        lab.q.ask("undo", removed["undo"])
        for n in range(1, 11):
            submission, = lab.rows("SELECT * FROM submission WHERE id=?", lab.job(n)["submission_id"])
            outputs(lab, BY_TAG[n], lab.ids[n], submission)
    result = {"tasks": summary, "states": dict(Counter(row["state"] for row in summary)),
              "attempts": len(runs), "hashes": downloads}
    atomic(lab.report / "results.json", json.dumps(result, indent=2))
    lab.trace("Checked attempts, messages, outputs and process exits", states=result["states"], attempts=len(runs))
    return result
