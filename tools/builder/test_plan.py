"""Selection and execution contracts without builds, app launches or real queues."""

from collections import Counter
from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host, selection, targets, test
from builder.plan import CARGO, CHECKS, CONTRACTS, DEFERRED, HOST_CHECKS, plan, select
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
            "docs/agents/TipSweep.java": ["engine", "links", "replay", "scenarios", "submission"],
            "backend/engine/database/check.py": ["database"],
            "backend/engine/database/schema.sql": ["regression"],
            "backend/engine/src/experiments.rs": ["regression"],
            "backend/engine/src/experiments/tests.rs": ["regression"],
            "backend/engine/src/files/clean.rs": ["regression"],
            "backend/engine/src/files/work_tests/cleaning.rs": ["files"],
            "backend/engine/src/operations/tests/moves.rs": ["operations"],
            "backend/pages/src/queue/schedule/tests/zoom.rs": ["page-queue"],
            "backend/pages/src/jobs/list.rs": ["page-frame", "window"],
            "backend/pages/src/projects/mod.rs": ["page-frame", "window"],
            "backend/engine/src/gateway/inputs.rs": ["replay", "whole-way"],
            "tools/check_jobs.py": ["bridge-folders", "history", "replay", "workflow"],
            "tools/check_bridge.py": ["bridge-folders", "history", "replay", "workflow"],
            "tools/check_clients.py": ["bridge-folders", "history", "replay", "workflow"],
            "backend/pages/examples/lab_screen.rs": ["history", "scenarios"],
            "tools/builder/test_execution.py": ["workflow"],
            "design/previews/example.js": [],
            "design/export-example.mjs": ["example", "pages-apart"],
            "frontend/windows/src/shared/tokens.css": ["colours"],
            "frontend/windows/src/style.css": ["pages-apart"],
            "design/shared/look.css": ["colours"],
            "design/files/files.css": ["colours", "pages-apart"],
            "frontend/windows/src/files/files.css": ["colours", "pages-apart"],
            "design/jobs/example.css": ["pages-apart"],
            "tools/test_check_history.py": ["history"],
            "tools/test_scenarios.py": ["scenarios"],
            "backend/shared/src/python.rs": ["cli", "pages", "shared", "whole-way", "window"],
            "backend/engine/src/runs/python.rs": ["runs"],
            "sdk/python/comsol_runner/client.py": ["python-sdk"],
            "sdk/python/tests/test_runner.py": ["python-sdk"],
            "examples/async_optimization/fem.py": ["python-example"],
            "tools/scenarios/remote.py": ["bridge-folders", "history", "scenarios"],
            "tools/scenarios/node.py": ["bridge-folders", "history", "scenarios"],
            "backend/engine/src/files/clean/recovery.rs": ["regression"],
            "frontend/windows/src/shared/contract.ts": ["contract", "pages-apart", "typescript"],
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

    def test_host_requirements_survive_mixed_edits_and_regression(self):
        root = "backend/engine/src/runs/"
        for path, check, local, other in (
                ("windows.rs", "runs-windows", "win32", "darwin"),
                ("windows/resources.rs", "runs-windows", "win32", "linux"),
                ("unix.rs", "runs-unix", "darwin", "win32"),
                ("unix/mac.rs", "runs-mac", "darwin", "win32"),
                ("unix/linux.rs", "runs-linux", "linux", "darwin")):
            with self.subTest(path=path):
                self.assertEqual(plan([root + path], platform=local)["checks"], ["runs"])
                remote = plan([root + path], platform=other)
                self.assertEqual(remote["checks"], [check])
                self.assertEqual(remote["deferred"], [check])
                mixed = [root + path, root + "worker/mod.rs"]
                self.assertEqual(plan(mixed, platform=other)["checks"], ["runs", check])
                full = plan(mixed, "release", platform=other)
                self.assertEqual(full["checks"], ["regression", check])
                self.assertEqual(full["deferred"], [check])
                self.assertEqual(full["retained"], ["runs"])
        self.assertEqual(plan([root + "unix.rs"], platform="linux")["checks"], ["runs"])
        contract = "frontend/windows/src/shared/contract.ts"
        for platform in ("win32", "darwin"):
            pending = [] if platform == "win32" else ["contract"]
            for node in ("edit", "release"):
                self.assertEqual(plan([contract], node, platform=platform)["deferred"], pending)
            self.assertEqual(plan([], checks=["contract"], platform=platform)["deferred"], pending)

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
                           {"gaps": "text"}, {"gaps": [" "]}, {"gaps": ["plain text"]},
                           {"gaps": [{"kind": "host", "text": "x"}]}, {"gaps": [{"kind": "manual", "text": " "}]},
                           {"gaps": [{"kind": "manual", "text": "x", "host": "windows"}]},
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
            for args in (["--module", "swift"], ["--module", "missing"], ["--check", "regression"], ["--check", "swift"],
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
        self.assertEqual(plan(["backend/pages/src/queue/list.rs"])["checks"], ["page-frame", "page-queue", "window"])
        combined = plan(["backend/pages/src/queue/list.rs", "backend/shared/src/work.rs"])
        self.assertEqual(combined["checks"], ["cli", "pages", "shared", "whole-way", "window"])

    def test_manual_or_new_inputs_block_even_with_known_consumers_and_overrides(self):
        manual = ["backend/engine/src/restart_probe.rs", "tools/desktop/sample.ps1",
                  "research/memory_cases.py", "research/measure_history.py",
                  "tools/python_jobs/check.py", "tools/python_jobs/dual.py", "tools/python_jobs/probe.py",
                  "tools/python_jobs/field_ops.py", "tools/python_jobs/science.py",
                  "tools/python_bench/run.py", "tools/python_bench/workload.py"]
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
                             ("backend/engine/src/files/clean/recovery.rs", "incomplete"),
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

    def test_python_checks_discover_only_offline_suites(self):
        for name, folder in (("python-sdk", "sdk/python/tests"), ("python-example", "examples/async_optimization")):
            history = Mock()
            test.execute(history, name, [])
            history.run.assert_called_once()
            args, kwargs = history.run.call_args
            self.assertEqual(args, (name, name, sys.executable, "-B", "-m", "unittest", "discover", "-s", folder))
            self.assertIs(kwargs["validate"], host.python_cases)
            env = kwargs["env"]
            self.assertEqual(Path(env["COMSOLQ_HOME"]).parent, Path(env["TMPDIR"]))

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
            self.assertIn("python-sdk", steps)
            self.assertIn("python-example", steps)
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
        self.assertEqual(selected["checks"], ["engine", "engine-shared", "replay", "whole-way"])
        self.assertEqual(test.CARGO["engine-shared"][-1], "shared::")

    def test_engine_uses_private_home_and_filtered_cases(self):
        history = Mock()
        test.execute(history, "memory", [])
        args, kwargs = history.run.call_args
        self.assertEqual(args[2:], ("cargo", "test", "--locked", "-p", "comsolq-engine", "--lib", "--", "memory::"))
        self.assertEqual(kwargs["filters"], ["memory::"])
        self.assertFalse(Path(kwargs["env"]["COMSOLQ_HOME"]).exists())

    def test_database_check_runs_the_synthetic_driver(self):
        history = Mock()
        test.execute(history, "database", [])
        self.assertEqual(history.run.call_args.args[-2:], ("-B", "backend/engine/database/check.py"))
        self.assertEqual(plan([], checks=["database"])["checks"], ["database"])


class Routes(unittest.TestCase):
    """Routes that prove a changed behavior and keep what a focused run cannot prove."""

    def gaps(self, paths, *args):
        return " ".join(plan(paths, *args)["gaps"])

    def test_gateway_defers_replay_instead_of_an_empty_filter(self):
        self.assertNotIn("gateway", CARGO)
        self.assertNotIn("gateway", CHECKS)
        self.assertIn("replay", DEFERRED)
        for paths in (["backend/engine/src/gateway/tests.rs"], ["backend/engine/src/gateway/mod.rs"]):
            selection = plan(paths)
            self.assertEqual(selection["checks"], ["replay", "whole-way"])
            self.assertEqual(selection["tier"], "T2")
            self.assertIn("Gateway has only replay cases", " ".join(selection["gaps"]))
            self.assertIn("Replay is deferred", " ".join(selection["gaps"]))
        mixed = plan(["backend/engine/src/gateway/tests.rs", "backend/engine/src/files/fetch.rs"])
        self.assertEqual(mixed["checks"], ["files", "replay", "whole-way"])
        self.assertEqual(plan([], checks=["replay"])["checks"], ["replay"])
        with self.assertRaises(ValueError):
            plan([], checks=["gateway"])

    def test_other_replay_areas_have_distinct_gaps(self):
        areas = {"backend/engine/src/runs/worker/tests.rs": "Worker replay",
                 "backend/engine/src/runs/worker/remote/tests.rs": "Worker replay",
                 "backend/engine/src/submission/tests.rs": "Submission replay",
                 "backend/engine/src/execution/remote_tests.rs": "Remote execution replay",
                 "backend/engine/src/engine/sizing_tests.rs": "engine sizing replay",
                 "backend/engine/src/shared/doors.rs": "shared door replay"}
        products = {"backend/engine/src/runs/worker/mod.rs": "Worker replay",
                    "backend/engine/src/submission.rs": "Submission replay",
                    "backend/engine/src/submission/batch.rs": "Submission replay",
                    "backend/engine/src/execution/remote.rs": "Remote execution replay",
                    "backend/engine/src/engine/sizing.rs": "engine sizing replay",
                    "backend/engine/src/shared/log.rs": "shared door replay"}
        for deferred, group in ((True, areas), (False, products)):
            for path, text in group.items():
                with self.subTest(path=path):
                    selection = plan([path])
                    self.assertEqual("replay" in selection["checks"], deferred)
                    self.assertEqual(sum(text in gap for gap in selection["gaps"]), 1)
                    self.assertEqual(any("Replay is deferred" in gap for gap in selection["gaps"]), deferred)
        self.assertEqual(len({text for path in areas for text in plan([path])["gaps"] if "ignored here" in text}), 5)
        self.assertEqual(set(areas) | {"backend/engine/src/gateway/tests.rs"}, set(host.REPLAY_FILES))
        for path in ("backend/engine/src/schedule/forecast.rs", "backend/engine/src/files/fetch.rs"):
            self.assertNotIn("replay", self.gaps([path]).lower(), path)
        self.assertNotIn("ignored here", self.gaps(["backend/engine/src/runs/worker/tests.rs"], "release"))

    def test_jobs_and_projects_run_the_frame_library_cases(self):
        self.assertEqual(CARGO["page-frame"], ["comsolq-pages", "--lib", "--", "window::"])
        for path in ("backend/pages/src/jobs/mod.rs", "backend/pages/src/projects/mod.rs"):
            selection = plan([path])
            self.assertEqual(selection["checks"], ["page-frame", "window"])
            self.assertIn("Mac bridge", " ".join(selection["gaps"]))
        self.assertEqual(plan(["backend/pages/src/jobs/mod.rs", "backend/pages/src/window.rs"])["checks"],
                         ["cli", "pages", "window"])
        self.assertEqual(plan(["backend/pages/src/projects/mod.rs", "backend/shared/src/work.rs"])["checks"],
                         ["cli", "pages", "shared", "whole-way", "window"])
        self.assertIn("Mac bridge", self.gaps(["backend/shared/src/work.rs"]))
        self.assertNotIn("Mac bridge", self.gaps(["backend/pages/src/queue/tests/editing.rs"]))

    def test_escalation_keeps_obligations_and_blockers(self):
        paths = ["backend/engine/database/schema.sql", "tools/builder/src/build.rs", "frontend/mac/Queue/Chart.swift"]
        for node in ("edit", "release"):
            selection = plan(paths, node)
            self.assertEqual(selection["tier"], "T3")
            self.assertEqual(selection["checks"], ["adapter", "regression"])
            self.assertEqual(selection["retained"], ["pages-apart", "swift", "workflow"])
            self.assertEqual(selection["reasons"]["tools/builder/src/build.rs"], ["workflow", "adapter"])
            gaps = " ".join(selection["gaps"])
            self.assertIn("Builder verify comsolrunner", gaps)
            self.assertIn("Use a Mac", gaps)
            self.assertEqual("--node release" in gaps, node == "edit")
        windows = plan(["backend/engine/database/schema.sql", "frontend/windows/src/main.ts"], "release")
        self.assertIn("Use a Windows host", " ".join(windows["gaps"]))
        self.assertEqual(windows["retained"], ["pages-apart", "typescript"])
        gateway = plan(["backend/engine/src/files/clean.rs", "backend/engine/src/gateway/tests.rs"])
        self.assertEqual(gateway["checks"], ["regression"])
        self.assertIn("replay", gateway["retained"])
        self.assertIn("Gateway has only replay cases", " ".join(gateway["gaps"]))
        blocked = plan(["backend/engine/src/restart_probe.rs", "research/new.py", "backend/engine/src/lib.rs"],
                       "release")
        self.assertEqual(blocked["unknown"], ["research/new.py"])
        self.assertIn("backend/engine/src/restart_probe.rs", blocked["manual"])
        with patch.object(test, "Checks") as history, patch.object(test, "dispatch", return_value=None), \
                patch.dict(os.environ, RUN_HISTORY_SOURCE="claude"), redirect_stdout(io.StringIO()) as output:
            self.assertEqual(test.main(["run", "--node", "release", "--paths", "research/new.py",
                                        "backend/engine/src/lib.rs"]), 1)
        self.assertEqual(json.loads(output.getvalue())["status"], "incomplete")
        history.assert_not_called()
        full = plan([], "release")
        self.assertEqual((full["checks"], full["retained"]), (["regression"], []))
        self.assertIn("No path list was given", " ".join(full["gaps"]))
        self.assertNotIn("No path list", self.gaps(["backend/engine/src/lib.rs"], "release"))
        with redirect_stdout(io.StringIO()) as output:
            self.assertEqual(test.main(["plan", "--full"]), 0)
        self.assertIn("No path list was given", " ".join(json.loads(output.getvalue())["gaps"]))

    def test_client_fixture_lab_and_database_edits_keep_their_behavior(self):
        expected = {"tools/check_jobs.py": "BridgeFolders", "tools/check_bridge.py": "BridgeFolders",
                    "tools/check_clients.py": "BridgeFolders", "docs/agents/TipSweep.java": "does not permit a real solve",
                    "backend/engine/src/lab.rs": "test-lab feature",
                    "backend/pages/examples/lab_screen.rs": "test-lab feature",
                    "backend/engine/database/check.py": "12,000 jobs"}
        for path, text in expected.items():
            with self.subTest(path=path):
                selection = plan([path])
                self.assertIn(text, " ".join(selection["gaps"]))
                self.assertNotIn("regression", selection["checks"])
        sample = plan(["docs/agents/TipSweep.java"])
        self.assertTrue({"engine", "submission", "replay"} <= set(sample["checks"]))
        self.assertIn("Submission replay", " ".join(sample["gaps"]))

    def test_suite_gaps_survive_module_selection_and_escalation(self):
        for module, path in (("lab", "backend/engine/src/lab.rs"),
                             ("lab", "backend/pages/examples/lab_screen.rs"),
                             ("clients", "tools/check_bridge.py"),
                             ("gateway", "backend/engine/src/gateway/mod.rs"),
                             ("database-check", "backend/engine/database/check.py"),
                             ("links", "docs/agents/TipSweep.java")):
            by_path = plan([path])
            by_module = plan([], modules=[module])
            for key in ("checks", "tier", "execution", "gaps"):
                self.assertEqual(by_path[key], by_module[key], path)
            self.assertEqual(by_module["reasons"]["module:" + module], by_path["reasons"][path])
        self.assertNotIn("test-lab", " ".join(plan([], checks=["scenarios"])["gaps"]))
        paths = ["backend/engine/src/lab.rs", "backend/pages/examples/lab_screen.rs",
                 "backend/engine/database/schema.sql", "tools/builder/src/build.rs"]
        full = plan(paths, "release")
        self.assertEqual(full["deferred"], ["adapter"])
        self.assertEqual(full["retained"], ["history", "scenarios", "workflow"])
        self.assertEqual(set(full["reasons"]), set(paths))
        self.assertEqual(sum("test-lab" in gap for gap in full["gaps"]), 1)

    def test_test_leaves_keep_their_owner_without_unrelated_consumers(self):
        root = Path(host.ROOT)
        leaves = {"backend/engine/src/schedule/tests": ["schedule"],
                  "backend/engine/src/operations/tests": ["operations"],
                  "backend/engine/src/files/work_tests": ["files"],
                  "backend/pages/src/queue/tests": ["page-queue"],
                  "backend/pages/src/queue/schedule/tests": ["page-queue"]}
        for folder, checks in leaves.items():
            directory = root / folder
            files = sorted(directory.glob("*.rs"))
            self.assertTrue(files, folder)
            parent = directory.with_suffix(".rs").read_text(encoding="utf-8")
            included = re.findall(r'^include!\("([^"]+\.rs)"\);', parent, re.MULTILINE)
            self.assertCountEqual(included, [f"{directory.name}/{file.name}" for file in files], folder)
            for file in files:
                path = file.relative_to(root).as_posix()
                self.assertEqual(plan([path])["checks"], checks, path)
            # A removed or renamed leaf keeps the whole owning filter, never an empty selection.
            gone = [f"{folder}/gone.rs", f"{folder}/{files[0].name}"]
            self.assertEqual(plan(gone)["checks"], checks)
        # Parents hold shared fixtures and the include list, so they keep every consumer.
        parents = {"backend/engine/src/schedule/tests.rs": ["schedule"],
                   "backend/engine/src/operations/tests.rs": ["operations", "whole-way"],
                   "backend/engine/src/files/work_tests.rs": ["files", "whole-way"],
                   "backend/pages/src/queue/tests.rs": ["page-frame", "page-queue", "window"],
                   "backend/pages/src/queue/schedule/tests.rs": ["page-frame", "page-queue", "window"]}
        # Product edits keep consumers. Scheduler ordering, capacity, forecast and Cutoff keep the seeded queues.
        products = {"backend/engine/src/operations/edit.rs": ["operations", "whole-way"],
                    "backend/engine/src/files/work.rs": ["files", "whole-way"],
                    "backend/pages/src/queue/schedule/scale.rs": ["page-frame", "page-queue", "window"],
                    **{f"backend/engine/src/schedule/{name}.rs": ["schedule"]
                       for name in ("resources", "machine")},
                    "backend/engine/src/schedule/mod.rs": ["engine", "schedule"],
                    "backend/engine/src/schedule/forecast.rs": ["queue", "schedule"]}
        for path, checks in {**parents, **products}.items():
            self.assertEqual(plan([path])["checks"], checks, path)
        mixed = plan(["backend/engine/src/operations/tests/moves.rs", "backend/engine/src/operations/edit.rs"])
        self.assertEqual(mixed["checks"], ["operations", "whole-way"])
        for path in ("backend/engine/src/files/clean.rs", "backend/engine/src/files/clean/recovery.rs",
                     "backend/engine/database/schema.sql"):
            self.assertEqual(plan([path, "backend/engine/src/files/work_tests/undo.rs"])["checks"],
                             ["regression"], path)

    def test_shared_edits_restore_consumers(self):
        for inputs, checks in (
                (["tools/test_check_history.py", "tools/builder/test.py"], ["history", "workflow"]),
                (["tools/test_scenarios.py", "tools/scenarios/remote.py"], ["bridge-folders", "history", "scenarios"]),
                (["design/files/files.css", "design/queue/queue.css"], ["colours", "pages-apart"])):
            self.assertEqual(plan(inputs)["checks"], checks, inputs)

    def test_replay_files_are_the_files_with_ignored_replay_cases(self):
        root = Path(host.ROOT)
        ignored = re.compile(r"#\[ignore\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*fn replay_")
        found = {file.relative_to(root).as_posix() for file in (root / "backend/engine/src").rglob("*.rs")
                 if ignored.search(file.read_text("utf-8"))}
        self.assertEqual(found, set(host.REPLAY_FILES))
        self.assertEqual(host.REPLAY_CASES, tuple(host.REPLAY_FILES.values()))

    def test_workloads_cover_every_check_and_module(self):
        workloads = json.loads((Path(host.ROOT) / "tools/builder/config/workloads.json").read_text(encoding="utf-8"))
        self.assertEqual(set(workloads["checks"]), set(CHECKS))
        self.assertEqual(set(workloads["modules"]), set(suites.load(CHECKS)))
        self.assertTrue(all(workloads["checks"][name] == "review" for name in DEFERRED))


HEAD, SELECTOR = "1" * 40, "2" * 64
# The runner reads these four checks through history.inspect. Everything else starts a process.
READS = ("pages-apart", "colours", "links", "example")


def summarized(paths=(), node="edit", platform="darwin", modules=(), checks=(), rules=False, full=False):
    """The native plan and its summary, with a fixed commit and selector identity."""
    paths = sorted(set(paths))
    native, detail = select(paths, node, rules, modules=list(modules), checks=list(checks), platform=platform)
    args = SimpleNamespace(paths=paths, module=list(modules), check=list(checks), rules=rules, full=full)
    with patch.object(selection, "head", return_value=HEAD), patch.object(selection, "selector", return_value=SELECTOR):
        return native, test.summary(native, detail, paths, args, node)


def planned(*args):
    with redirect_stdout(io.StringIO()) as output, redirect_stderr(io.StringIO()) as errors:
        code = test.main(["plan", *args])
    return code, json.loads(output.getvalue()), errors.getvalue()


def samples():
    """Inputs taken from the rule sources: every declared path and glob, manual and replay inputs and prose."""
    found = {"README.md", "docs/testing.md", "design/previews/example.js", "nowhere/new.bin", *suites.MANUAL,
             *host.REPLAY_FILES}
    for file in suites.MODULES.glob("*/suite.json"):
        for pattern in json.loads(file.read_text(encoding="utf-8"))["paths"]:
            found.add(pattern.replace("**/", "").replace("**", "sample/item.rs").replace("*", "sample"))
    return sorted(found)


def closed_by_regression(platform):
    """Gaps that a host regression step on this platform verifies: deferred suite gaps and this host's windows."""
    texts = {gap["text"] for file in suites.MODULES.glob("*/suite.json")
             for gap in json.loads(file.read_text(encoding="utf-8")).get("gaps", ()) if gap["kind"] == "deferred"}
    own = {"win32": "Use a Windows host for Tauri tests", "darwin": "Use a Mac for the native bridge"}.get(platform)
    return lambda gap: gap in texts or bool(own) and gap.startswith(own)


class Summary(unittest.TestCase):
    """The public selection states the native plan exactly, derived here from the plan and the rule sources."""

    def faithful(self, native, summary, node, platform):
        checks, deferred = native["checks"], native["deferred"]
        runnable = [name for name in checks if name not in deferred]
        processes = {name: process["name"] for process in test.cargo_processes([n for n in runnable if n in CARGO])
                     for name in process["checks"]}
        units = list(dict.fromkeys(processes.get(name, name) for name in runnable))
        refused = bool(native["manual"] or native["unknown"] or (node != "release" and "regression" in checks))
        held = ["typescript"] if "typescript" in runnable and "contract" in deferred else []
        self.assertEqual([step["id"] for step in summary["steps"]], [] if refused else [u for u in units if u not in held])
        pending = {item["id"]: item for item in summary["pending"]}
        structural = {**{name: "host" if name in HOST_CHECKS else "deferred" for name in deferred},
                      **{"manual:" + path: "manual" for path in native["manual"]},
                      **{"unmapped:" + path: "unmapped" for path in native["unknown"]},
                      **({name: "deferred" for name in units} if refused else {name: "host" for name in held})}
        review = sorted(key for key, names in native["reasons"].items() if names == ["review"])
        if review:
            structural["review"] = "review"
            self.assertEqual(pending["review"]["paths"], review)
        for key, kind in structural.items():
            self.assertEqual(pending[key]["kind"], kind, key)
        for name in deferred:
            self.assertIn(pending[name]["reason"], native["gaps"], name)
            if name in HOST_CHECKS:
                platforms = HOST_CHECKS[name]
                self.assertEqual(pending[name]["host"], "windows" if platforms == ("win32",) else
                                 "macos" if platforms == ("darwin",) else "unix")
        if refused:
            self.assertTrue(all(pending[name]["reason"].startswith("Not run: ") for name in units))
        carried = Counter(item["reason"] for item in summary["pending"])
        note = [gap for gap in native["gaps"] if gap.startswith("No path list was given")]
        regression = [step for step in summary["steps"] if step["id"] == "regression"]
        closes = closed_by_regression(platform)
        closed = [gap for gap in native["gaps"] if regression and closes(gap)]
        for gap in native["gaps"]:
            if gap in note:
                self.assertTrue(summary["steps"])
                self.assertTrue(all(gap in step["reasons"] for step in summary["steps"]))
                self.assertEqual(carried[gap], 0)
            elif gap in closed:
                # The run that verifies it states it as a reason. It is not left pending.
                self.assertEqual(sum(gap in step["reasons"] for step in summary["steps"]), 1, gap)
                self.assertIn(gap, regression[0]["reasons"])
                self.assertEqual(carried[gap], 0, gap)
            else:
                self.assertFalse(any(gap in step["reasons"] for step in summary["steps"]), gap)
                self.assertEqual(carried[gap], sum(text == gap for text in native["manual"].values()) or 1, gap)
        # Nothing extra: each other item carries one native gap.
        extra = [item for item in summary["pending"] if item["id"] not in structural]
        self.assertTrue(all(item["reason"] in native["gaps"] for item in extra))
        self.assertEqual(len(extra), len({gap for gap in native["gaps"] if gap not in note and gap not in closed}
                                         - {pending[key]["reason"] for key in structural}))
        # A whole Cargo target runs every case. No filtered check of the same target survives beside it.
        for process in test.cargo_processes([name for name in runnable if name in CARGO]):
            self.assertTrue("" not in process["filters"] or process["filters"] == [""], process["name"])
        for step in summary["steps"]:
            self.assertEqual(step["kind"] == "inspect", step["id"] in READS, step["id"])
            self.assertEqual(step["kind"] == "cargo", step["id"] in processes.values(), step["id"])
        selection.check(summary)

    def test_every_rule_input_appears_exactly_once(self):
        inputs = samples()
        self.assertGreater(len(inputs), 100)
        for platform in ("darwin", "win32", "linux"):
            for node in ("edit", "release"):
                for path in inputs:
                    with self.subTest(path=path, node=node, platform=platform):
                        self.faithful(*summarized([path], node, platform), node, platform)
                with self.subTest(node=node, platform=platform):
                    self.faithful(*summarized(inputs, node, platform), node, platform)
            for name in suites.load(CHECKS):
                if name not in ("swift", "regression"):
                    with self.subTest(module=name, platform=platform):
                        self.faithful(*summarized(modules=[name], platform=platform), "edit", platform)
            for name in sorted(set(CHECKS) - {"rules", "regression", "swift"}):
                with self.subTest(check=name, platform=platform):
                    self.faithful(*summarized(checks=[name], platform=platform), "edit", platform)
            self.faithful(*summarized(rules=True, platform=platform), "edit", platform)
            self.faithful(*summarized(node="release", platform=platform, full=True), "release", platform)

    def test_each_duty_is_one_gap_and_keeps_its_declared_kind(self):
        inputs = samples()
        for paths, modules in ((inputs, ()), ((), sorted(set(suites.load(CHECKS)) - {"swift"}))):
            native, detail = select(list(paths), modules=list(modules))
            ids = [item["id"] for item in detail["duties"]]
            self.assertEqual(len(ids), len(set(ids)))
            self.assertEqual(list(dict.fromkeys(item["reason"] for item in detail["duties"])), native["gaps"])
        declared = 0
        for file in sorted(suites.MODULES.glob("*/suite.json")):
            for index, gap in enumerate(json.loads(file.read_text(encoding="utf-8")).get("gaps", ()), 1):
                with self.subTest(module=file.parent.name, gap=index):
                    pending = {item["id"]: item for item in summarized(modules=[file.parent.name])[1]["pending"]}
                    found = pending[f"gap:{file.parent.name}:{index}"]
                    self.assertEqual((found["kind"], found["reason"], found["covers"]),
                                     (gap["kind"], gap["text"], [file.parent.name]))
                    declared += 1
        self.assertEqual(declared, 5)

    def test_host_regression_closes_what_waits_for_it_and_nothing_else(self):
        gateway = summarized(["backend/engine/src/gateway.rs"])[1]
        self.assertEqual(next(item for item in gateway["pending"] if item["id"] == "gap:gateway:1")["kind"], "deferred")
        for path, gap in (("backend/engine/src/gateway.rs", "gap:gateway:1"), ("tools/check_jobs.py", "gap:clients:1"),
                          ("docs/agents/TipSweep.java", "gap:links:1")):
            with self.subTest(path=path):
                native, release = summarized([path], "release")
                (step,) = [step for step in release["steps"] if step["id"] == "regression"]
                text = next(item["reason"] for item in select([path], "release")[1]["duties"] if item["id"] == gap)
                self.assertIn(text, native["gaps"])
                self.assertIn(text, step["reasons"])
                self.assertNotIn(gap, [item["id"] for item in release["pending"]])
        # Refused at T3, the regression step does not run, so its gaps stay pending.
        daily = summarized(["backend/engine/src/files/clean/recovery.rs", "backend/engine/src/gateway.rs"])[1]
        self.assertIn("gap:gateway:1", [item["id"] for item in daily["pending"]])
        page, app = "frontend/windows/src/style.css", "frontend/mac/Queue/Chart.swift"
        for platform, closed, other in (("win32", "gap:windows-frontend", "gap:mac-app"),
                                        ("darwin", "gap:mac-app", "gap:windows-frontend")):
            with self.subTest(platform=platform):
                native, release = summarized([page, app], "release", platform)
                pending = {item["id"]: item for item in release["pending"]}
                self.assertNotIn(closed, pending)
                self.assertEqual(pending[other]["kind"], "host")
                self.assertEqual(pending[other]["host"], "macos" if other == "gap:mac-app" else "windows")
                (step,) = release["steps"]
                self.assertEqual(sum(gap in step["reasons"] for gap in native["gaps"] if gap.startswith("Use a ")), 1)
        linux = {item["id"] for item in summarized([page, app], "release", "linux")[1]["pending"]}
        self.assertLessEqual({"gap:windows-frontend", "gap:mac-app"}, linux)
        for node in ("edit", "release"):
            lab = {item["id"]: item for item in summarized(["tools/test_scenarios.py"], node)[1]["pending"]}
            self.assertEqual(lab["gap:scenario-lab"]["kind"], "manual", node)

    def test_a_schedule_change_runs_engine_and_schedule_and_keeps_host_replay(self):
        native, summary = summarized(["backend/engine/src/schedule/mod.rs"])
        engine, schedule = summary["steps"]
        self.assertEqual((engine["id"], engine["target"], engine["filters"]),
                         ("engine", "cargo test --locked -p comsolq-engine --bin comsolq-engine", ["engine::"]))
        self.assertEqual((schedule["id"], schedule["target"], schedule["filters"]),
                         ("schedule", "cargo test --locked -p comsolq-engine --lib", ["schedule::"]))
        (replay,) = summary["pending"]
        self.assertEqual((replay["id"], replay["kind"]), ("replay:engine", "deferred"))
        self.assertEqual([replay["reason"]], native["gaps"])
        leaf = summarized(["backend/engine/src/schedule/resources.rs"])[1]
        self.assertEqual(([step["id"] for step in leaf["steps"]], leaf["pending"]), (["schedule"], []))
        both = summarized(["backend/engine/src/schedule/mod.rs", "backend/engine/src/schedule/forecast.rs"])[1]
        self.assertEqual([step["id"] for step in both["steps"]], ["engine queue", "schedule"])
        self.assertEqual(both["steps"][0]["filters"], ["engine::", "queue::"])

    def test_recovery_keeps_its_native_tier_and_never_reads_as_a_daily_check(self):
        for paths in (["backend/engine/src/files/clean/recovery.rs"],
                      ["backend/engine/src/files/clean/recovery.rs", "backend/engine/src/files/work_tests/undo.rs"]):
            native, daily = summarized(paths)
            self.assertEqual((native["tier"], native["checks"]), ("T3", ["regression"]))
            self.assertEqual(daily["steps"], [])
            pending = {item["id"]: item for item in daily["pending"]}
            self.assertEqual(set(pending), {"regression", "gap:release", "gap:other-platform"})
            self.assertEqual(pending["gap:release"]["kind"], "review")
            self.assertEqual(pending["regression"]["kind"], "deferred")
            self.assertIn("regression", pending["regression"]["covers"])
            release = summarized(paths, "release")[1]
            (step,) = release["steps"]
            self.assertEqual((step["id"], step["kind"]), ("regression", "regression"))
            self.assertEqual("files-tests" in step["covers"], len(paths) > 1)
            self.assertEqual([item["id"] for item in release["pending"]], ["gap:other-platform"])
            self.assertEqual(release["pending"][0]["host"], "windows")
        self.assertEqual(summarized(["backend/engine/src/files/clean.rs"], "release", "win32")[1]["pending"][0]["host"],
                         "macos")
        self.assertNotIn("host", summarized(["backend/engine/src/files/clean.rs"], "release", "linux")[1]["pending"][0])

    def test_reads_scheduling_launch_recovery_and_remote_stop_stay_apart(self):
        reads = summarized(["frontend/windows/src/style.css", "design/files/files.css"])[1]
        self.assertEqual({step["kind"] for step in reads["steps"]}, {"inspect"})
        self.assertEqual(reads["pending"], [])
        self.assertFalse({"regression", "files", "runs"} & {c for step in reads["steps"] for c in step["covers"]})
        mac = summarized(["backend/engine/src/runs/windows.rs"], platform="darwin")[1]
        self.assertEqual(mac["steps"], [])
        self.assertEqual([(item["id"], item["kind"], item["host"]) for item in mac["pending"]],
                         [("runs-windows", "host", "windows")])
        with patch.object(host, "WINDOWS", True):
            windows = summarized(["backend/engine/src/runs/windows.rs"], platform="win32")[1]
        (runs,) = windows["steps"]
        self.assertEqual(runs["covers"], ["runs-windows"])
        self.assertEqual(runs["filters"][:2], ["runs::", "--require"])
        self.assertIn("runs::windows::tests::reopen_only_the_live_run_and_end_only_its_job", runs["filters"])
        remote = summarized(["backend/engine/src/execution/remote.rs"])[1]
        self.assertEqual([step["id"] for step in remote["steps"]], ["execution", "whole-way"])
        self.assertEqual([item["id"] for item in remote["pending"]], ["replay:execution"])
        self.assertIn("Remote execution replay", remote["pending"][0]["reason"])
        stop = summarized(["backend/engine/src/execution/remote_tests.rs"])[1]
        self.assertEqual({item["id"] for item in stop["pending"]}, {"replay", "replay:execution"})

    def test_a_consumer_of_a_deferred_comparison_is_pending(self):
        contract = ["frontend/windows/src/shared/contract.ts"]
        mac = summarized(contract, platform="darwin")[1]
        self.assertEqual([step["id"] for step in mac["steps"]], ["pages-apart"])
        pending = {item["id"]: item for item in mac["pending"]}
        self.assertEqual(set(pending), {"contract", "typescript"})
        self.assertEqual((pending["typescript"]["kind"], pending["typescript"]["host"]), ("host", "windows"))
        windows = summarized(contract, platform="win32")[1]
        self.assertEqual([(step["id"], step["needs"], step["host"]) for step in windows["steps"]],
                         [("contract", [], "windows"), ("pages-apart", [], "any"), ("typescript", ["contract"], "any")])
        self.assertEqual(windows["pending"], [])

    def declared_uses(self, path):
        """What the suite declarations say about a changed path, read here from suite.json without the planner."""
        declared = {file.parent.name: json.loads(file.read_text(encoding="utf-8"))
                    for file in suites.MODULES.glob("*/suite.json")}
        loaded = suites.load(CHECKS)
        home = suites.owner(path, loaded).id
        found = {}
        for name in declared[home]["checks"]:
            pairs = found.setdefault(name, {(home, "owner")})
            if name in HOST_CHECKS:
                pairs.add((name, "platform"))
            if name in CONTRACTS:
                pairs.add((name, "contract"))
            elif (name in declared and name != home and name in declared[name]["checks"]
                  and not any(pattern.fullmatch(path) for pattern in loaded[name].patterns)):
                pairs.add((name, "imports"))
        return found

    def test_steps_name_the_modules_that_use_a_changed_path(self):
        def consumers(paths, platform="darwin", node="edit"):
            return {step["id"]: {(item["module"], item["kind"]) for item in step.get("consumers", ())}
                    for step in summarized(paths, node, platform)[1]["steps"]}
        self.assertEqual(consumers(["backend/engine/src/schedule/mod.rs"]), {
            "engine": {("schedule-api", "owner"), ("engine", "imports")}, "schedule": {("schedule-api", "owner")}})
        self.assertEqual(consumers(["backend/engine/src/schedule/forecast.rs"]), {
            "queue": {("forecast", "owner"), ("queue", "imports")}, "schedule": {("forecast", "owner")}})
        contract = {("contract", "owner")}
        self.assertEqual(consumers(["frontend/windows/src/shared/contract.ts"], "win32"), {
            "contract": {*contract, ("contract", "platform"), ("contract", "contract")},
            "pages-apart": contract, "typescript": contract})
        with patch.object(host, "WINDOWS", True):
            self.assertEqual(consumers(["backend/engine/src/runs/windows.rs"], "win32"),
                             {"runs": {("runs-windows", "owner"), ("runs-windows", "platform")}})
        # A host regression run names what each absorbed check stood for.
        (regression,) = consumers(["backend/engine/src/schedule/mod.rs"], node="release").values()
        self.assertEqual(regression, {("schedule-api", "owner"), ("engine", "imports")})
        # Requests without a changed path name no consumer.
        for step in [*summarized(modules=["shared"])[1]["steps"], *summarized(rules=True)[1]["steps"]]:
            self.assertNotIn("consumers", step)
        # Every single changed path: each step names exactly what the declarations say about its checks.
        for platform in ("darwin", "win32"):
            for path in samples():
                native, summary = summarized([path], platform=platform)
                if not summary["steps"] or path not in native["reasons"]:
                    continue
                with self.subTest(path=path, platform=platform):
                    declared = self.declared_uses(path)
                    absorbed = select([path], platform=platform)[1]["absorbed"]
                    for step, unit in zip(summary["steps"], [u for u in test.schedule(native, [path])
                                                             if u["id"] in {s["id"] for s in summary["steps"]}]):
                        expected = {pair for name, pairs in declared.items()
                                    if absorbed.get(name, name) in unit["checks"] for pair in pairs}
                        self.assertEqual({(i["module"], i["kind"]) for i in step.get("consumers", ())}, expected)

    def test_consumers_follow_the_reader_limits(self):
        _, summary = summarized(["backend/engine/src/schedule/mod.rs"])
        step = summary["steps"][0]
        many = [dict(module=f"m{index}", kind="imports") for index in range(selection.MAX_CONSUMERS)]
        selection.check(dict(summary, steps=[dict(step, consumers=many)]))
        for broken in (many + [dict(module="extra", kind="imports")], [many[0], many[0]],
                       [dict(module="a\x07", kind="owner")], [dict(module=" ", kind="owner")],
                       [dict(module="a", kind="x" * 1025)]):
            with self.assertRaises(ValueError):
                selection.check(dict(summary, steps=[dict(step, consumers=broken)]))
        scope = selection._Scope({"reasons": {}}, {"owners": {}, "absorbed": {},
                                                   "consumers": {"a": {(f"m{i}", "owner") for i in range(513)}}})
        self.assertEqual(scope.consumers(["a"]), [])
        scope.uses["a"].pop()
        self.assertEqual(len(scope.consumers(["a"])), 512)

    def test_scope_is_exact(self):
        whole = summarized(["backend/pages/src/window.rs"])[1]["steps"]
        focused = summarized(["backend/pages/src/queue/list.rs"])[1]["steps"]
        self.assertEqual([(s["id"], s["filters"]) for s in focused],
                         [("page-frame page-queue", ["window::", "queue::"]), ("window", [])])
        self.assertEqual(next(s for s in whole if s["id"] == "pages")["filters"], [])
        self.assertEqual(next(s for s in whole if s["id"] == "pages")["target"], focused[0]["target"])
        root = Path(host.ROOT)
        swift = sorted(path.relative_to(root).as_posix() for path in (root / "frontend/mac").rglob("*.swift"))[:2]
        (parse,) = [s for s in summarized([*swift, "frontend/mac/Gone.swift"])[1]["steps"] if s["id"] == "swift"]
        self.assertEqual((parse["target"], parse["filters"]), ("xcrun swiftc -frontend -parse", swift))
        self.assertEqual(test.swift_inputs([*swift, "frontend/mac/Gone.swift"]), swift)

    def test_sources_name_the_input_kind_and_the_commit(self):
        commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=host.ROOT, text=True).strip()
        with patch.object(test, "changed", return_value=["backend/engine/src/memory.rs"]):
            for args, kind, paths in ((["--paths", "backend/engine/src/memory.rs"], "paths", ["backend/engine/src/memory.rs"]),
                                      ([], "worktree", ["backend/engine/src/memory.rs"]),
                                      (["--module", "memory"], "module", []), (["--check", "memory"], "module", []),
                                      (["--rules"], "module", []), (["--full"], "module", []),
                                      (["--node", "release"], "module", [])):
                with self.subTest(args=args):
                    code, document, errors = planned(*args)
                    self.assertEqual((code, errors), (0, ""))
                    self.assertEqual(document["selection"]["source"],
                                     {"kind": kind, "paths": paths, "base": None, "head": commit})
                    self.assertEqual((document["selection"]["project"], document["selection"]["root"]),
                                     ("comsolrunner", "."))
                    self.assertEqual(list(document)[-1], "selection")
        self.assertEqual(planned("--rules")[1]["selection"]["steps"][0]["reasons"], ["--rules"])

    def test_plan_output_is_native_beside_the_selection(self):
        for args in (["--paths", "backend/engine/src/schedule/mod.rs"], ["--paths", "README.md", "nowhere/new.bin"],
                     ["--module", "lab"], ["--full"]):
            code, document, _ = planned(*args)
            document.pop("selection")
            paths = args[1:] if args[0] == "--paths" else []
            native = plan(paths, "release" if args == ["--full"] else "edit", modules=args[1:] if args[0] == "--module" else ())
            self.assertEqual((code, document), (0, native))

    def test_an_unpublishable_selection_is_withheld_and_the_plan_stays(self):
        long = "nowhere/" + "x" * 1020
        many = [f"nowhere/{index:04d}/" + "y" * 90 for index in range(3000)]
        for paths, reason in (([long], "1,024"), (["nowhere/a\tb.rs"], "unprintable"), (many, "262144")):
            with self.subTest(reason=reason):
                code, document, errors = planned("--paths", *paths)
                self.assertEqual(code, 0)
                self.assertNotIn("selection", document)
                self.assertEqual(document, plan(sorted(paths)))
                self.assertIn("Selection withheld.", errors)
                self.assertIn(reason, errors)
        with patch.object(selection, "summarize", side_effect=KeyError("bug")):
            code, document, errors = planned("--paths", "README.md")
        self.assertEqual((code, document), (0, plan(["README.md"])))
        self.assertIn("KeyError", errors)

    def test_publication_is_create_only_and_bounded(self):
        _, summary = summarized(["backend/engine/src/schedule/mod.rs"])
        with scratch("comsol-runner", "selection-") as folder:
            target = Path(folder) / "selection.json"
            selection.publish(str(target), summary)
            self.assertEqual(json.loads(target.read_bytes()), summary)
            with self.assertRaises(FileExistsError):
                selection.publish(str(target), summary)
            with self.assertRaises(ValueError):
                selection.publish("selection.json", summary)
            big = dict(summary, pending=[dict(id=f"unmapped:{i}", kind="unmapped", reason="r" * 1000)
                                         for i in range(300)])
            with self.assertRaises(ValueError):
                selection.publish(str(Path(folder) / "big.json"), big)
            self.assertFalse((Path(folder) / "big.json").exists())
            longest = dict(summary, source=dict(summary["source"], paths=["a/" + "x" * 1022]))
            selection.check(longest)
            # A step may share its ID with a pending item, as Builder's reader allows.
            selection.check(dict(summary, pending=[*summary["pending"], dict(summary["pending"][0], id="engine")]))
            for broken in (dict(summary, steps=[*summary["steps"], summary["steps"][0]]),
                           dict(summary, source=dict(summary["source"], paths=["a/" + "x" * 1023])),
                           dict(summary, pending=[*summary["pending"], dict(summary["pending"][0])]),
                           dict(summary, pending=[dict(summary["pending"][0], paths=["a.rs", "a.rs"])]),
                           dict(summary, pending=[dict(summary["pending"][0], reason="x" * 1025)]),
                           dict(summary, pending=[dict(summary["pending"][0], id="a\x1bb")]),
                           dict(summary, source=dict(summary["source"], paths=["a/../b"]))):
                with self.assertRaises(ValueError):
                    selection.check(broken)

    def test_selector_identifies_rule_content_without_line_endings(self):
        with scratch("comsol-runner", "rules-") as folder:
            root = Path(folder)
            (root / "tools/builder").mkdir(parents=True)
            (root / "tools/testing/modules/one").mkdir(parents=True)
            (root / "tools/builder/plan.py").write_bytes(b"a\nb\n")
            (root / "tools/testing/modules/one/suite.json").write_bytes(b"{}\n")
            first = selection.selector(root)
            (root / "tools/builder/plan.py").write_bytes(b"a\r\nb\r\n")
            self.assertEqual(selection.selector(root), first)
            (root / "tools/testing/modules/one/suite.json").write_bytes(b"{ }\n")
            self.assertNotEqual(selection.selector(root), first)
            (root / "tools/builder/notes.txt").write_bytes(b"not a rule")
            (root / "tools/testing/modules/one/suite.json").write_bytes(b"{}\n")
            self.assertEqual(selection.selector(root), first)


if __name__ == "__main__":
    from builder.direct import suite
    suite("workflow")
