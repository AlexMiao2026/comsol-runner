"""Selection and execution contracts without builds, app launches or real queues."""

from contextlib import redirect_stdout
import io
import json
import os
import re
import sys
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import host, targets, test
from builder.plan import CARGO, CHECKS, DEFERRED, plan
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
                           {"gaps": "text"}, {"gaps": [" "]},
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
        leaves = {"backend/engine/src/schedule/tests": (4, ["schedule"]),
                  "backend/engine/src/operations/tests": (6, ["operations"]),
                  "backend/engine/src/files/work_tests": (4, ["files"]),
                  "backend/pages/src/queue/tests": (6, ["page-queue"]),
                  "backend/pages/src/queue/schedule/tests": (4, ["page-queue"])}
        for folder, (count, checks) in leaves.items():
            files = sorted((root / folder).glob("*.rs"))
            self.assertEqual(len(files), count, folder)
            for file in files:
                path = file.relative_to(root).as_posix()
                self.assertEqual(plan([path])["checks"], checks, path)
                self.assertIn(file.stem + ".rs", (file.parent.parent / (file.parent.name + ".rs")).read_text())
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


if __name__ == "__main__":
    from builder.direct import suite
    suite("workflow")
