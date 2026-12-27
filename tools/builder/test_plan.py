"""Selection and execution contracts without builds, app launches or real queues."""

from contextlib import redirect_stdout
import io
import json
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host, test
from builder.plan import plan


class Selection(unittest.TestCase):
    def test_batch_is_local_and_commit_and_push_use_same_evidence(self):
        paths = ["README.md", "backend/engine/src/schedule/tests.rs", "backend/engine/src/schedule/resources.rs"]
        choice = plan(paths)
        self.assertEqual(choice["checks"], ["schedule"])
        for node in ("commit", "push"):
            self.assertEqual(plan(paths, node), choice)
        self.assertEqual(plan(paths, "release")["checks"], ["regression"])

    def test_contracts_include_consumers_and_remove_redundant_filters(self):
        self.assertEqual(plan(["backend/pages/src/queue/list.rs"])["checks"], ["page-queue", "window"])
        combined = plan(["backend/pages/src/queue/list.rs", "backend/shared/src/work.rs"])
        self.assertEqual(combined["checks"], ["cli", "pages", "shared", "whole-way", "window"])

    def test_daily_never_builds_for_review_unknown_or_regression(self):
        for path, status in (("README.md", "review"), ("new/tool", "incomplete"),
                             ("backend/engine/src/shared/database.rs", "incomplete")):
            with patch.object(test, "Checks") as history, redirect_stdout(io.StringIO()) as output:
                code = test.main(["run", "--json", "--paths", path])
            self.assertEqual(json.loads(output.getvalue())["status"], status)
            self.assertEqual(code, int(status == "incomplete"))
            history.assert_not_called()

    def test_orchestration_changes_cover_both_entry_points(self):
        for path in ("tools/check.py", "tools/check_scenarios.py", "tools/builder/host.py",
                     "tools/builder/lab.py", "tools/builder/checks.py", "tools/builder/test.py"):
            self.assertEqual(plan([path])["checks"], ["history", "workflow"], path)

    def test_regression_uses_replay_only_after_a_successful_build(self):
        for replay in (False, True):
            history = Mock()
            history.run.side_effect = lambda name, *args, **kwargs: replay if name == "replay" else True
            with patch.object(host, "WINDOWS", False), patch.object(host, "replay_tests") as worker, \
                    patch.object(host, "live_pages") as pages:
                test.execute(history, "regression", [])
            steps = [call.args[0] for call in history.run.call_args_list]
            self.assertIn("programs", steps)
            self.assertIn("database", steps)
            self.assertEqual(worker.called, replay)
            self.assertEqual(pages.called, replay)
            self.assertEqual("jobs" in steps, replay)
            self.assertEqual("bridge" in steps, replay)

    def test_only_explicit_flags_run_regression(self):
        with patch.object(test, "Checks") as history, redirect_stdout(io.StringIO()):
            for args in (["--f"], ["--paths", "../README.md"], ["--paths", "D:\\README.md"]):
                self.assertEqual(test.cli(["run", *args]), 1)
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(test.main(["run", "--paths", "./backend//engine/src/./files/clean.rs",
                                            "--paths", "README.md"]), 1)
            self.assertEqual(json.loads(output.getvalue())["checks"], ["regression"])
        history.assert_not_called()

    def test_selection_unions_index_worktree_and_untracked(self):
        with patch.object(test.subprocess, "check_output", side_effect=[b"a\0b\0", b"b\0c\0", b"d\0"]) as git:
            self.assertEqual(test.changed(), ["a", "b", "c", "d"])
        self.assertIn("--cached", git.call_args_list[0].args[0])
        self.assertNotIn("--cached", git.call_args_list[1].args[0])

    def test_engine_shared_has_its_own_tests_and_consumers(self):
        selected = plan(["backend/engine/src/shared/doors.rs"])
        self.assertEqual(selected["checks"], ["engine", "engine-shared", "whole-way"])
        self.assertEqual(test.CARGO["engine-shared"][-1], "shared::")

    def test_engine_uses_private_home_and_filtered_cases(self):
        history = Mock()
        test.execute(history, "memory", [])
        args, kwargs = history.run.call_args
        self.assertEqual(args[2:], ("cargo", "test", "--locked", "-p", "comsolq-engine", "--lib", "--", "memory::"))
        self.assertTrue(kwargs["require_cases"])
        self.assertFalse(Path(kwargs["env"]["COMSOLQ_HOME"]).exists())


if __name__ == "__main__":
    from builder.direct import suite
    suite("workflow")
