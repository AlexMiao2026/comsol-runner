"""Exercise the lab driver without starting a queue, SSH or COMSOL."""

import io
import os
import subprocess
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

from scenarios import lab, remote, solver


class Disconnect(unittest.TestCase):
    def setUp(self):
        self.now = 0
        self.disconnect_at = 13
        clock = patch.object(lab, "time", SimpleNamespace(monotonic=lambda: self.now))
        clock.start()
        self.addCleanup(clock.stop)
        self.run_lab = lab.Lab.__new__(lab.Lab)
        self.run_lab.options = SimpleNamespace(mode="solver")
        self.run_lab.trace = Mock()
        self.run_lab.rows = lambda sql: [{"job_id": "J24"}] if "SELECT job_id" in sql else []
        self.run_lab.q = SimpleNamespace(
            ask=self.ask, command=self.command, proc=SimpleNamespace(wait=self.wait))

    def ask(self, *args, timeout=90):
        self.assertEqual(args, ("machine", "Lab"))
        return {"online": self.now < self.disconnect_at}

    def wait(self, timeout):
        self.assertGreater(timeout, 0)
        self.now += timeout
        raise subprocess.TimeoutExpired("engine", timeout)

    def command(self, args, timeout):
        self.assertEqual(args[:3], ["wait", "J24", "--for"])
        self.now += int(args[3].removesuffix("s"))
        return SimpleNamespace(returncode=4, stdout="")

    def test_active_solver_does_not_hide_disconnect_at_13_seconds(self):
        self.run_lab.online(False)
        self.assertGreaterEqual(self.now, 13)
        self.assertLessEqual(self.now, 15)
        self.run_lab.trace.assert_called_once_with("Link offline")

    def test_disconnect_after_15_seconds_fails(self):
        self.disconnect_at = 16
        with self.assertRaises(TimeoutError):
            self.run_lab.online(False)
        self.assertLessEqual(self.now, 15)
        self.run_lab.trace.assert_not_called()

    def test_machine_reply_must_arrive_by_the_original_deadline(self):
        def reply(*args, timeout):
            self.assertEqual(timeout, 1)
            self.now = reply_at
            return {"online": False}

        self.run_lab.q.ask = reply
        self.now, reply_at = 14, 15
        self.run_lab.online(False, started=0)
        self.now, reply_at = 14, 15.01
        with self.assertRaises(TimeoutError):
            self.run_lab.online(False, started=0)

    def test_engine_exit_is_not_a_disconnect(self):
        self.run_lab.q.proc.wait = Mock(return_value=1)
        with self.assertRaisesRegex(RuntimeError, "Queue engine exited"):
            self.run_lab.online(False)

    def test_job_wait_keeps_its_subscription_budget(self):
        self.run_lab.pump()
        self.assertEqual(self.now, 4)
        self.run_lab.options.mode = "replay"
        self.run_lab.pump()
        self.assertEqual(self.now, 5)


class SolverTolerance(unittest.TestCase):
    def test_only_the_second_cpu_solve_uses_the_wider_tolerance(self):
        run = SimpleNamespace(
            rows=lambda sql, n: [{"folder": str(n)}], job=lambda n: {"submission_id": n},
            attempts=lambda n: [{"used_cudss": True}], trace=Mock())
        for changed, delta in ((12, 5e-6), (12, 2e-5), (13, 5e-6), (14, 5e-6)):
            def table(path):
                return [[hz, 1 + delta if int(path.parts[0]) == changed else 1] for hz in range(50, 401, 50)]

            with self.subTest(case=changed, delta=delta), patch.object(solver, "table", table):
                if changed == 12 and delta < 1e-5:
                    solver.numeric_checks(run)
                else:
                    with self.assertRaisesRegex(RuntimeError, f"Case {changed} disagrees"):
                        solver.numeric_checks(run)


class SshRoute(unittest.TestCase):
    def test_supervisor_and_bridge_use_the_same_config(self):
        for config in ("", "test folder/ssh config"):
            env = {"COMSOLQ_LAB_SSH_CONFIG": config, "PROGRAMDATA": "test-data"}
            with (
                self.subTest(config=config),
                patch.dict(os.environ, env),
                patch.object(remote.shutil, "which", return_value="ssh"),
                patch.object(remote.subprocess, "Popen") as start,
            ):
                start.return_value.stdout = io.StringIO(
                    '{"root":"/Volumes/APFS/0_tmp/testing/comsol-runner/cq48-12345678"}\n')
                helper = remote.Remote("lab", "Code/Comsol/comsol-runner", "replay")
                supervisor = start.call_args.args[0]
                link = helper.link()
                self.assertEqual(link["ssh"][:-1], supervisor[:-1])
                self.assertEqual(link["client"]["PROGRAMDATA"], "test-data")
                self.assertIn("-oStrictHostKeyChecking=yes", supervisor)
                if config:
                    self.assertEqual(supervisor[1:3], ["-F", os.path.abspath(config)])
                else:
                    self.assertNotIn("-F", supervisor)


if __name__ == "__main__":
    from builder.direct import suite
    suite("scenarios")
