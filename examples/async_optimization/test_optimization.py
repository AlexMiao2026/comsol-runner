"""Offline checks for the finite elements and the client restart boundaries."""

import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from fem import assemble, solve
from optimize import optimize
from strategies import STRATEGIES


class Queue:
    """Deliver the newest pending job first and keep receipts across restarts."""

    def __init__(self):
        self.jobs = {}
        self.receipts = {}
        self.calls = []
        self.windows = []
        self.interrupt = None
        self.replacements = {}

    def submit(self, script, proposal, *, request_id, **options):
        self.calls.append(request_id)
        job = self.receipts.setdefault(request_id, f"J{len(self.receipts) + 1}")
        if self.jobs.setdefault(job, proposal.copy()) != proposal:
            raise ValueError("Changed inputs for the same request.")
        if self.interrupt == "reply":
            self.interrupt = None
            raise TimeoutError("Lost submit response.")
        return {"id": job}

    def completed(self, jobs, *, timeout):
        self.windows.append(jobs)
        job = self.replacements.get(jobs[-1], jobs[-1])
        yield dict(id=job, state="done", params=self.jobs[job])

    def fetch(self, job, destination):
        if "." in job:
            destination = destination / job
        destination.mkdir(parents=True, exist_ok=True)
        proposal = self.jobs[job]
        value = proposal["x"] ** 2 + proposal["y"] ** 2
        result = dict(proposal, value=value, residual=0.0)
        if self.interrupt == "mismatch":
            result["seed_id"] = "another-seed"
        (destination / "result.json").write_text(json.dumps(result), encoding="utf-8")
        if self.interrupt == "copy":
            self.interrupt = None
            raise TimeoutError("Lost fetch response.")
        return {"code": 0}


class OptimizationTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)
        self.queue = Queue()

    def search(self):
        return optimize(self.queue, self.folder, budget=3, inflight=2)

    def test_refill_and_resume(self):
        self.queue.interrupt = "reply"
        with self.assertRaises(TimeoutError):
            self.search()
        self.queue.interrupt = "copy"
        with self.assertRaises(TimeoutError):
            self.search()
        result = self.search()
        self.assertEqual(set(result), set(STRATEGIES))
        self.assertEqual(len(self.queue.jobs), 9)
        self.assertEqual(len(self.queue.calls), 10)
        self.assertEqual(self.queue.calls[0], self.queue.calls[1])
        self.assertEqual(self.queue.windows[:3], [["J1", "J2"], ["J1", "J2"], ["J1", "J3"]])
        self.assertEqual(max(map(len, self.queue.windows)), 2)
        self.assertEqual(result, self.search())
        self.assertEqual(len(self.queue.calls), 10)
        records = json.loads((self.folder / "checkpoint.json").read_text(encoding="utf-8"))
        self.assertEqual(records["pending"], {})
        for name, rows in records["history"].items():
            self.assertEqual(len(rows), 3)
            for i, row in enumerate(rows):
                self.assertEqual((row["x"], row["y"]), STRATEGIES[name](rows[:i]))

    def test_grouped_replacement_ignores_old_single_result_after_restart(self):
        options = dict(budget=1, inflight=1, strategy="compass")
        self.queue.interrupt = "copy"
        with self.assertRaises(TimeoutError):
            optimize(self.queue, self.folder, **options)
        proposal = self.queue.jobs["J1"]
        old = self.folder / proposal["seed_id"] / "result.json"
        old.write_text(json.dumps(dict(proposal, value=99, residual=0)), encoding="utf-8")
        self.queue.replacements["J1"] = "J3.1"
        self.queue.jobs["J3.1"] = proposal
        result = optimize(self.queue, self.folder, **options)["compass"]
        self.assertEqual(result["job"], "J3.1")
        self.assertEqual(result["value"], 0.5)
        self.assertEqual(self.queue.calls, [proposal["seed_id"]])

    def test_bad_result_and_changed_settings_are_rejected(self):
        self.queue.interrupt = "mismatch"
        with self.assertRaisesRegex(ValueError, "mismatched"):
            self.search()
        with self.assertRaisesRegex(ValueError, "same settings"):
            optimize(self.queue, self.folder, budget=4, inflight=2)

    def test_each_search_uses_its_own_observations(self):
        for name, propose in STRATEGIES.items():
            with self.subTest(name=name):
                a = dict(x=0.2, y=0.3, value=0.0)
                b = dict(x=0.7, y=0.8, value=1.0)
                self.assertNotEqual(propose([a, b]), propose([dict(a, value=2.0), b]))


class HeatTests(unittest.TestCase):
    def test_triangle_assembly_and_solve(self):
        matrix, load = assemble(0.3, 0.6, 8)
        self.assertEqual(len(matrix), 49)
        self.assertAlmostEqual(sum(matrix[24].values()), 0.0)
        for index, row in enumerate(matrix):
            self.assertGreater(load[index], 0)
            for column, value in row.items():
                self.assertEqual(value, matrix[column][index])
        hot = solve(0.3, 0.6)
        far = solve(0.9, 0.1)
        self.assertLess(hot["value"], far["value"])
        self.assertGreater(hot["value"], 0)
        self.assertLessEqual(hot["residual"], 1e-10)
