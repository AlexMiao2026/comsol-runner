"""Selection and execution contracts without builds, app launches or real queues."""

from contextlib import redirect_stdout
import io
import json
import os
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host, targets, test
from builder.plan import plan
from scratch import scratch
from testing import suites


class Declarations(unittest.TestCase):
    def test_native_targets_match_the_build_inventory(self):
        self.assertEqual(json.loads(targets.OUTPUT.read_bytes()), targets.native_targets(),
                         "Refresh with python3 -B tools/builder/targets.py")

    def test_path_precedence_and_consumer_coverage(self):
        expected = {
            "frontend/windows/src-tauri/tests/contract.rs": ["regression"],
            "frontend/windows/tsconfig.json": ["pages-apart", "typescript"],
            "frontend/mac/bridge/src/lib.rs": ["regression"],
            "frontend/mac/Package.swift": ["regression"],
            "backend/engine/src/main.rs": ["regression"],
            "backend/engine/examples/replay/scenario.rs": ["regression"],
            "backend/pages/tests/live.rs": ["regression"],
            "backend/engine/src/lab.rs": ["history", "scenarios"],
            "tools/login.zsh": ["cli", "pages", "shared", "whole-way", "window"],
            "tools/builder/queue_entry.py": ["history", "workflow"],
            "docs/agents/TipSweep.java": ["links", "scenarios"],
            "backend/engine/database/check.py": ["history", "workflow"],
            "backend/engine/database/schema.sql": ["regression"],
            "backend/engine/src/files/clean.rs": ["regression"],
            "backend/engine/src/files/work_tests/cleaning.rs": ["files", "whole-way"],
            "backend/engine/src/operations/tests/moves.rs": ["operations", "whole-way"],
            "backend/pages/src/queue/schedule/tests/zoom.rs": ["page-queue", "window"],
            "backend/pages/src/jobs/list.rs": ["window"],
            "design/previews/example.js": [],
            "design/export-example.mjs": ["example", "pages-apart"],
            "frontend/windows/src/shared/tokens.css": ["colours"],
            "frontend/windows/src/style.css": ["colours", "pages-apart"],
            "frontend/mac/Shared/Tokens.swift": ["colours"],
            "frontend/mac/Queue/Chart.swift": ["pages-apart", "swift"],
            "tools/builder/src/build.rs": ["adapter", "workflow"],
            "tools/builder/config/targets.json": ["workflow"],
            "tools/testing/modules/queue/suite.json": ["workflow"],
        }
        for path, checks in expected.items():
            with self.subTest(path=path):
                result = plan([path])
                self.assertEqual(result["checks"], checks)
                self.assertFalse(result["unknown"])
        package = plan(["frontend/mac/Package.swift"])
        self.assertEqual(package["tier"], "T3")
        self.assertTrue(any("Mac" in gap for gap in package["gaps"]))

    def test_only_declared_checks_and_relative_paths_are_accepted(self):
        with scratch("comsol-runner", "suite-") as root:
            file = Path(root) / "one/suite.json"
            file.parent.mkdir()
            data = dict(version=1, id="one", paths=["one/**"], tier=1, checks=["workflow"])
            file.write_text(json.dumps(data), encoding="utf-8")
            self.assertEqual(suites.route("one/sub/item", suites.load(["workflow"], Path(root))), (1, ["workflow"], "standard"))
            for change in ({"checks": ["run command"]}, {"paths": ["../outside"]}, {"tier": True},
                           {"checks": ["regression"]}, {"execution": {"preferredMode": "direct"}},
                           {"execution": {"expectedDurationMs": -1}}, {"execution": {"expectedDurationMs": True}},
                           {"version": 2}, {"id": "other"}):
                file.write_text(json.dumps({**data, **change}), encoding="utf-8")
                with self.assertRaises(ValueError):
                    suites.load(["regression"] if change.get("checks") == ["regression"] else ["workflow"], Path(root))

    def test_modules_keep_consumers_and_individual_checks_stay_local(self):
        with patch.object(test, "changed", side_effect=AssertionError("Unexpected Git discovery")):
            for args, checks in ((["--module", "files"], ["files", "whole-way"]),
                                 (["--check", "files", "operations"], ["files", "operations"])):
                with redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(test.main(["plan", *args]), 0)
                self.assertEqual(json.loads(output.getvalue())["checks"], checks)
            for args in (["--module", "missing"], ["--check", "regression"], ["--check", "swift"],
                         ["--module", "files", "--node", "release"], ["--check", "files", "--full"]):
                with redirect_stdout(io.StringIO()):
                    self.assertEqual(test.cli(["plan", *args]), 1)


class Selection(unittest.TestCase):
    def setUp(self):
        # An in-process simulated run must never submit a real workflow or consume its receipt.
        dispatch = patch.object(test, "dispatch", return_value=None)
        self.addCleanup(dispatch.stop)
        dispatch.start()

    def test_modes_preserve_selection_and_guard_mixed_inputs(self):
        for key in ("modules", "checks"):
            selection = {key: ["workflow"]}
            self.assertEqual(plan([], **selection)["execution"]["executionMode"], "quick")
            for mode in ("standard", "quick", "direct"):
                choice = plan([], mode=mode, reason="private-value", **selection)
                self.assertEqual(choice["checks"], ["workflow"])
                self.assertEqual(choice["execution"], {"preferredMode": "quick", "executionMode": mode,
                                                        "reason": "other"})
        for paths in ([], ["tools/builder/test_plan.py", "unknown"], ["README.md", "tools/builder/plan.py"],
                      ["tools/check.py"], ["backend/engine/src/lib.rs"]):
            self.assertEqual(plan(paths)["execution"]["preferredMode"], "standard")
        self.assertEqual(plan(["tools/builder/plan.py"])["execution"]["preferredMode"], "quick")
        self.assertEqual(plan([], checks=["workflow", "history"])["execution"]["preferredMode"], "standard")

    def test_options_before_action_never_enter_dispatch(self):
        with redirect_stdout(io.StringIO()) as output:
            self.assertEqual(test.cli(["--reason", "private-value", "run", "--mode", "standard"]), 1)
        self.assertNotIn("private-value", output.getvalue())
        test.dispatch.assert_not_called()

    def test_run_requires_source_before_git_or_dispatch(self):
        for source in ("", "invalid"):
            with patch.dict(os.environ, RUN_HISTORY_SOURCE=source), patch.object(test, "changed") as git, \
                    redirect_stdout(io.StringIO()):
                self.assertEqual(test.cli(["run", "--mode", "quick"]), 1)
                git.assert_not_called()
                test.dispatch.assert_not_called()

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

    def test_manual_or_new_inputs_block_even_with_known_consumers_and_overrides(self):
        manual = ["backend/engine/src/restart_probe.rs", "tools/desktop/sample.ps1",
                  "research/memory_cases.py", "research/measure_history.py"]
        unknown = ["research/new.py", "tools/desktop/new.m"]
        selection = plan([*manual, *unknown, "tools/builder/plan.py"])
        self.assertEqual(selection["checks"], ["workflow"])
        self.assertEqual(selection["execution"]["preferredMode"], "standard")
        self.assertCountEqual(selection["unknown"], unknown)
        self.assertCountEqual(selection["manual"], manual)
        for path in manual:
            self.assertEqual(selection["reasons"][path], ["manual"])
            self.assertIn(selection["manual"][path], selection["gaps"])
        for path in [*manual, *unknown]:
            for args in (["--mode", "quick"], ["--node", "release", "--mode", "direct"]):
                with patch.object(test, "recorded_run") as record, redirect_stdout(io.StringIO()) as output:
                    self.assertEqual(test.main(["run", "--paths", path, "tools/builder/plan.py", *args]), 1)
                self.assertEqual(json.loads(output.getvalue())["status"], "incomplete")
                record.assert_not_called()

    def test_daily_never_builds_for_review_unknown_or_regression(self):
        for path, status in (("README.md", "review"), ("new/tool", "incomplete"),
                             ("frontend/mac/Package.swift", "incomplete"),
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
