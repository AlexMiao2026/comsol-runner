"""Offline CLI contract checks. No command or queue is started."""

import csv
import io
import json
import subprocess
import sys
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from comsol_runner import Runner, RunnerError


def result(data, code=0):
    raw = json.dumps({"code": code, "data": data}).encode()
    return subprocess.CompletedProcess([], code, raw, b"")


def process(*frames):
    child = MagicMock()
    child.__enter__.return_value = child
    child.stdout = io.BytesIO(b"".join(json.dumps(f).encode() + b"\n" for f in frames))
    child.poll.return_value = None
    return child


def frame(key, jobs=(), removed=(), **fields):
    return {"type": "update", "cursor": key * 32, "jobs": list(jobs),
            "removed": list(removed), **fields}


def member(index, state):
    return {"id": f"J7.{index}", "state": state, "params": {"seed_id": str(index)}}


class Commands(unittest.TestCase):
    @patch("subprocess.run")
    def test_submit_preserves_request_and_project(self, run):
        response = {"id": "J7", "jobs": ["J7"], "duplicates": [], "requestId": "round-1"}
        run.return_value = result(response)
        client = Runner("runner", cwd="fan-noise", env={"COMSOLQ_HOME": "test-queue"})
        for _ in range(2):
            self.assertEqual(client.submit(
                "run model.py", {"seed_id": 8}, request_id="round-1", environment="science",
                requires=["numpy", "scipy"], inputs=["helpers.py", "table.csv"],
                outputs=["*.json"], machine="win", cores=2, memory=4, force=True,
            ), response)
        self.assertEqual(run.call_args_list[0], run.call_args_list[1])
        self.assertEqual(run.call_args.args[0], [
            "runner", "submit", "run model.py", "seed_id=8", "--python", "science",
            "--requires", "numpy,scipy", "--input", "helpers.py", "--input", "table.csv",
            "--output", "*.json", "--request-id", "round-1", "--machine", "win",
            "--cores", "2", "--memory", "4", "--again", "--json",
        ])
        self.assertEqual(run.call_args.kwargs["cwd"], "fan-noise")
        self.assertEqual(run.call_args.kwargs["env"]["COMSOLQ_HOME"], "test-queue")

    @patch("subprocess.run")
    def test_batch_csv_lifetime_and_refusal(self, run):
        staged = []

        def check(args, **kwargs):
            path = Path(args[args.index("--runs") + 1])
            staged.append(path)
            with path.open(encoding="utf-8", newline="") as file:
                self.assertEqual(list(csv.reader(file)),
                                 [["seed_id", "text"], ["1", "a,b"], ["2", 'a"b']])
            return subprocess.CompletedProcess([], 2, b'{"error":"Key conflict","code":2}', b"")

        run.side_effect = check
        with self.assertRaisesRegex(RunnerError, "Key conflict") as failure:
            Runner().submit_batch("work.py", [{"text": "a,b", "seed_id": 1},
                                              {"seed_id": 2, "text": 'a"b'}], request_id="s1")
        self.assertEqual(failure.exception.code, 2)
        self.assertEqual(failure.exception.response["error"], "Key conflict")
        self.assertFalse(staged[0].exists())

    @patch("subprocess.run")
    def test_empty_or_unsafe_selections_never_run(self, run):
        for rows in ([], [{}], [{"x": 1}, {"y": 2}]):
            with self.assertRaises(ValueError):
                Runner().submit_batch("work.py", rows)
        for ids in ([], ["--mine"], ["J7", "--any"]):
            with self.assertRaises(ValueError):
                Runner().cancel(ids)
        run.assert_not_called()

    @patch("subprocess.run")
    def test_read_and_control_commands(self, run):
        client = Runner()
        for code in (0, 1, 3, 4, 6):
            run.return_value = result({"jobs": [], "messages": []}, code)
            self.assertEqual(client.wait("J7", timeout=0)["code"], code)
            self.assertEqual(run.call_args.args[0][1:], ["wait", "J7", "--for", "0s", "--json"])
        run.return_value = result({"files": ["J7.2/result.json"]}, 4)
        self.assertEqual(client.fetch("J7.2", "out")["code"], 4)
        self.assertEqual(run.call_args.args[0][1:], ["fetch", "J7.2", "--to", "out", "--json"])
        run.return_value = result({"jobs": ["J7.1"]})
        self.assertEqual(client.cancel("J7.1")["jobs"], ["J7.1"])
        self.assertEqual(run.call_args.args[0][1], "stop")
        run.return_value = result({"id": "J8", "jobs": ["J8"]})
        self.assertEqual(client.retry("J7.1", machine="mac")["id"], "J8")
        self.assertEqual(run.call_args.args[0][1:], ["again", "J7.1", "--machine", "mac", "--json"])
        run.return_value = subprocess.CompletedProcess([], 0, b"not JSON", b"")
        with self.assertRaises(RunnerError):
            client.queue()


class Subscriptions(unittest.TestCase):
    @patch("subprocess.Popen")
    def test_independent_readers_resume_on_demand(self, popen):
        one = frame("a", [member(1, "done"), {"id": "J70"}], replayed=True)
        two = frame("b", removed=["J70", "J7.2"])
        left, right = process(one, two), process(one, two)
        popen.side_effect = [left, right]
        client = Runner()
        with closing(client.watch("J7", cursor="c" * 32)) as a, closing(client.watch()) as b:
            self.assertEqual(next(a)["jobs"], [member(1, "done")])
            self.assertEqual(popen.call_args.args[0][-2:], ["--after", "c" * 32])
            offset = left.stdout.tell()
            self.assertEqual(next(b), one)
            self.assertEqual(next(b), two)
            self.assertEqual(left.stdout.tell(), offset)
            self.assertEqual(next(a)["removed"], ["J7.2"])
        left.kill.assert_called_once()
        right.kill.assert_called_once()

    @patch("subprocess.Popen")
    @patch("subprocess.run")
    def test_gap_history_and_duplicate_completion(self, run, popen):
        first = member(1, "done")
        second = member(2, "failed")
        third = member(3, "stopped")
        run.side_effect = [
            result({"jobs": [first, member(2, "waiting"), member(3, "waiting")]}),
            result({"jobs": [first, second, member(3, "running")]}),
        ]
        popen.return_value = process(
            frame("b", type="snapshot", reset="cursorUnavailable"),
            frame("c", [second], replayed=True),
            frame("d", [{"id": "J7.3", "state": "stopped"}]),
        )
        rows = list(Runner().completed("J7", cursor="a" * 32))
        self.assertEqual(rows, [first, second, third])
        self.assertEqual(run.call_count, 2)
        popen.return_value.kill.assert_called_once()

    @patch("subprocess.Popen")
    @patch("subprocess.run")
    def test_removed_job_reconciles_history(self, run, popen):
        run.side_effect = [result({"jobs": [member(1, "running")]}),
                           result({"jobs": [member(1, "done")]})]
        popen.return_value = process(frame("d", removed=["J7.1"]))
        self.assertEqual(list(Runner().completed("J7.1")), [member(1, "done")])

    @patch("subprocess.Popen")
    def test_partial_line_cannot_advance_checkpoint(self, popen):
        popen.return_value = process()
        popen.return_value.stdout = io.BytesIO(json.dumps(frame("a")).encode())
        with self.assertRaisesRegex(RunnerError, "Incomplete"):
            next(Runner().watch())
        popen.return_value.kill.assert_called_once()
