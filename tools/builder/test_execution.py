"""Execution contracts of the runner: case results, filter evidence and grouped Cargo processes.

Small fake outputs only. Nothing here starts Cargo, a build, an engine or a lab.
"""

from contextlib import contextmanager, nullcontext
import io
import json
import os
import subprocess
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import MagicMock, Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import checks, diagnostics, host, lab, selection, test
from scratch import scratch


def output(code, *lines):
    """A fake relay that reports these child lines and this exit code."""
    results = diagnostics.Results()
    for line in lines:
        results.line(line + "\n")
    return lambda *args: (code, results)


class History(checks.Checks):
    """Real step and evidence logic without a run record or a diagnostics file."""

    def __init__(self):
        super().__init__(host.ROOT)
        self.text = io.StringIO()

    def diagnostics(self):
        return self.text

    def update(self, **fields):
        pass


def quiet():
    return patch("sys.stdout", io.StringIO())


class Cases(unittest.TestCase):
    def test_libtest_lines_become_cases_and_counts(self):
        results = diagnostics.Results()
        for line in ("running 3 tests", "test files::a ... ok", "test files::b ... ignored, needs replay",
                     "test files::c ... FAILED", "test files::d has been running for over 60 seconds",
                     "test result: FAILED. 1 passed; 1 failed; 1 ignored; 0 measured; 9 filtered out"):
            results.line(line + "\n")
        self.assertEqual(results.cases, [("files::a", "ok"), ("files::b", "ignored"), ("files::c", "FAILED")])
        self.assertEqual(results.counts, {"tests": 3, "failed": 1, "skipped": 1})
        self.assertEqual(results.evidence(["files::b", "files::"]),
                         {"files::b": {"passed": 0, "failed": 0, "ignored": 1},
                          "files::": {"passed": 1, "failed": 1, "ignored": 1}})


class Evidence(unittest.TestCase):
    def run_step(self, history, relay, filters, name="files operations"):
        with patch.object(checks, "relay", relay), quiet():
            return history.run(name, name, "cargo", "test", filters=filters, checks=name.split())

    def test_zero_matches_beside_a_pass_fail_even_on_exit_zero(self):
        history = History()
        relay = output(0, "test files::a ... ok", "test result: ok. 1 passed; 0 failed; 0 ignored")
        self.assertFalse(self.run_step(history, relay, ["files::", "operatons::"]))
        self.assertEqual(history.steps[0]["status"], "failed")
        self.assertEqual(history.returncode, 0)
        self.assertIn("No passed test matches operatons::", history.text.getvalue())
        self.assertEqual(history.report()[0]["filters"]["files::"], {"passed": 1, "failed": 0, "ignored": 0})
        self.assertEqual(history.report()[0]["checks"], ["files", "operations"])
        self.assertNotIn("filters", history.steps[0])

    def test_ignored_cases_never_count(self):
        history = History()
        relay = output(0, "test gateway::tests::replay_a ... ignored, needs replay",
                       "test result: ok. 0 passed; 0 failed; 1 ignored")
        self.assertFalse(self.run_step(history, relay, ["gateway::tests::replay_"], "replay-tests"))
        self.assertEqual(history.wrong, 1)

    def test_whole_target_needs_one_passed_case(self):
        history = History()
        self.assertFalse(self.run_step(history, output(0, "running 0 tests"), [""], "pages"))
        self.assertTrue(self.run_step(history, output(0, "test queue::a ... ok"), ["", "queue::"], "pages"))

    def test_a_filter_counts_in_any_target_of_one_process(self):
        history = History()
        relay = output(0, "test runs::worker::tests::replay_a ... ok", "test result: ok. 1 passed; 0 failed; 0 ignored",
                       "test gateway::tests::replay_b ... ok", "test result: ok. 1 passed; 0 failed; 0 ignored")
        self.assertTrue(self.run_step(history, relay, ["runs::worker::tests::replay_", "gateway::tests::replay_"],
                                      "replay-tests"))
        self.assertEqual(history.steps[0]["results"], {"tests": 2, "failed": 0, "skipped": 0})

    def test_failing_child_keeps_the_first_failure(self):
        history = History()
        self.assertFalse(self.run_step(history, output(101, "test files::a ... FAILED"), ["files::"]))
        self.assertFalse(self.run_step(history, output(1), ["operations::"], "operations"))
        self.assertEqual([step["status"] for step in history.steps], ["failed", "failed"])
        self.assertEqual(history.returncode, 101)
        self.assertEqual(history.report()[0]["filters"]["files::"]["failed"], 1)

    def test_cancellation_stops_and_wins(self):
        history = History()
        self.run_step(history, output(101), ["files::"])
        with self.assertRaises(KeyboardInterrupt):
            self.run_step(history, output(-2, "test operations::a ... ok"), ["operations::"], "operations")
        self.assertEqual(history.steps[1]["status"], "cancelled")
        self.assertEqual(history.returncode, -2)


class Grouping(unittest.TestCase):
    def test_same_target_is_merged_with_a_filter_each(self):
        (process,) = test.cargo_processes(["files", "operations"])
        self.assertEqual(process["name"], "files operations")
        self.assertEqual(process["checks"], ["files", "operations"])
        self.assertEqual(process["filters"], ["files::", "operations::"])
        self.assertEqual(process["args"], ["comsolq-engine", "--bin", "comsolq-engine", "--", "files::", "operations::"])

    def test_different_targets_stay_apart(self):
        for names in (["files", "memory"], ["pages", "window"], ["files", "whole-way"], ["pages", "shared"]):
            with self.subTest(names=names):
                processes = test.cargo_processes(names)
                self.assertEqual([p["checks"] for p in processes], [[name] for name in names])

    def test_a_whole_target_absorbs_its_filters(self):
        (process,) = test.cargo_processes(["page-queue", "pages", "page-files"])
        self.assertEqual(process["args"], ["comsolq-pages", "--lib"])
        self.assertEqual(process["filters"], ["queue::", "", "files::"])

    def test_options_after_the_separator_are_never_merged(self):
        cargo = {**test.CARGO, "replay-like": ["comsolq-engine", "--bin", "comsolq-engine", "--", "--ignored", "replay_"]}
        with patch.object(test, "CARGO", cargo):
            processes = test.cargo_processes(["files", "replay-like", "operations"])
        self.assertEqual([p["checks"] for p in processes], [["files", "operations"], ["replay-like"]])
        self.assertEqual(processes[1]["args"][-2:], ["--ignored", "replay_"])
        self.assertEqual(processes[1]["filters"], ["replay_"])

    def test_misspelled_filter_fails_a_merged_process(self):
        history = History()
        (process,) = test.cargo_processes(["files", "operations"])
        relay = output(0, "test files::a ... ok", "test result: ok. 1 passed; 0 failed; 0 ignored")
        with patch.object(checks, "relay", relay), quiet():
            test.run_cargo(history, process)
        self.assertEqual(history.steps[0]["status"], "failed")
        self.assertIn("No passed test matches operations::", history.text.getvalue())

    def test_one_process_per_group_and_deferred_replay(self):
        history = Mock(steps=[], wrong=0, returncode=0, log=None)
        history.report.return_value = []
        result = test.plan([], checks=["adapter", "files", "memory", "operations", "replay"])
        with patch.object(test, "run_cargo") as cargo:
            self.assertEqual(test.run_checks(history, [], result, {}), 1)
        self.assertEqual([call.args[1]["checks"] for call in cargo.call_args_list], [["files", "operations"], ["memory"]])
        self.assertEqual(history.steps, [{"name": "adapter", "status": "deferred"},
                                         {"name": "replay", "status": "deferred"}])
        self.assertEqual(result["status"], "partial")

    def test_deferred_steps_do_not_change_the_stage(self):
        self.assertEqual(test.stage(["adapter", "regression"]), "regression")
        self.assertEqual(test.stage(["rules"]), "rules")
        self.assertEqual(test.stage(["files", "replay"]), "focused")

    def test_workflow_runs_both_unit_scripts(self):
        history = Mock()
        test.execute(history, "workflow", [])
        scripts = [call.args[-1] for call in history.run.call_args_list]
        self.assertEqual(scripts, ["tools/builder/test_plan.py", "tools/builder/test_execution.py"])


class Host(unittest.TestCase):
    def test_page_source_is_read_once_for_all_other_pages(self):
        with scratch("comsol-runner", "pages-") as directory:
            root = Path(directory)
            page = root / "design/jobs"
            page.mkdir(parents=True)
            source = page / "list.css"
            source.write_text("../settings/a ../files/b", encoding="utf-8")
            (page / "ignored.other").touch()
            with patch.object(host, "ROOT", root), patch.object(host, "BLOCKS", {"design": ("jobs", "queue")}), \
                    patch.object(Path, "read_text", autospec=True, side_effect=Path.read_text) as read:
                findings = host.pages_apart()
                read.assert_called_once_with(source, "utf-8")
                self.assertEqual(findings, ["design/jobs/list.css uses the page files. Shared things belong into shared.",
                                            "design/jobs/list.css uses the page settings. Shared things belong into shared.",
                                            "design has no folder queue"])
                read.side_effect = PermissionError("unreadable")
                with self.assertRaises(PermissionError):
                    host.pages_apart()

    def test_replay_runs_only_listed_cases_in_the_same_home(self):
        expected = [prefix + "a" for prefix in host.REPLAY_CASES] + [host.REPLAY_CASES[0] + "b"]
        listing = [name + ": test" for name in expected] + ["files::work_tests::move_child: test"]
        passed = [f"test {name} ... ok" for name in expected]
        history = History()
        with patch.object(host, "replay_program", return_value=(Path("replay"), [])), \
                patch.object(checks, "relay", side_effect=[output(0, *listing)(), output(0, *passed)()]) as relay, quiet():
            host.replay_tests(history)
        self.assertEqual([step["status"] for step in history.steps], ["passed", "passed"])
        first, second = relay.call_args_list
        self.assertEqual(first.args[0][-3:], ["--", "--ignored", "--list"])
        self.assertEqual(first.args[0][:-3], second.args[0][:second.args[0].index("--")])
        self.assertEqual(second.args[0][-len(host.REPLAY_CASES)-1:], ["--ignored", *host.REPLAY_CASES])
        self.assertIs(first.args[2], second.args[2])
        self.assertEqual(first.args[2]["COMSOLQ_REPLAY"], "replay")
        self.assertIn("COMSOLQ_HOME", first.args[2])
        self.assertEqual(history.report()[1]["filters"][host.REPLAY_CASES[0]]["passed"], 2)

    def test_invalid_replay_list_blocks_execution(self):
        listing = [prefix + "a: test" for prefix in host.REPLAY_CASES]
        for code, lines in ((0, []), (0, listing[:-1]), (0, [*listing, listing[0]]),
                            (0, [*listing, host.REPLAY_CASES[0] + "bad: malformed"]),
                            (0, [*listing, "files::tests::replay_new_case: test"]), (101, listing), (-2, listing)):
            history = History()
            with self.subTest(code=code, lines=lines), quiet(), \
                    patch.object(host, "replay_program", return_value=(Path("replay"), [])), \
                    patch.object(checks, "relay", return_value=output(code, *lines)()) as relay:
                if code == -2:
                    with self.assertRaises(KeyboardInterrupt):
                        host.replay_tests(history)
                    self.assertEqual(history.steps[0]["status"], "cancelled")
                else:
                    host.replay_tests(history)
                    self.assertEqual([step["status"] for step in history.steps], ["failed", "blocked"])
                self.assertEqual(history.returncode, code)
                relay.assert_called_once()

    def test_a_sibling_pass_cannot_replace_an_expected_replay_case(self):
        prefix = host.REPLAY_CASES[0]
        a, b = prefix + "a", prefix + "b"
        ok = f"test {b} ... ok"
        for tail in ([], [ok, ok], [ok, f"test {b} ... FAILED"], [f"test {b} ... ignored, helper"],
                     [f"test {b} ... FAILED"], [ok + " invalid"], [ok, f"test {b}_extra ... ok"]):
            history = History()
            with self.subTest(tail=tail), quiet(), patch.object(checks, "relay", output(0, f"test {a} ... ok", *tail)):
                self.assertFalse(history.run("replay-tests", "replay", "cargo", "test", filters=[prefix],
                                             required=[a, b], exact=True))
                self.assertEqual(history.steps[0]["status"], "failed")

    def test_generated_contract_is_read_only_and_blocks_its_consumer_on_failure(self):
        for platform, passed in (("win32", True), ("win32", False), ("darwin", False)):
            history = Mock(steps=[], wrong=0, returncode=0, log=None)
            history.run.return_value = passed
            selection = test.plan(["frontend/windows/src/shared/contract.ts"], platform=platform)
            with patch.dict(os.environ, COMSOLQ_REFRESH_CONTRACT="1"):
                test.run_checks(history, [], selection, {})
            calls = history.run.call_args_list
            self.assertEqual([call.args[0] for call in calls],
                             (["contract"] if platform == "win32" else []) + (["typescript"] if passed else []))
            if platform == "win32":
                self.assertEqual(calls[0].args[-3:], ("comsol-runner-windows", "--test", "contract"))
                self.assertEqual(calls[0].kwargs["required"], [host.CONTRACT_CASE])
                self.assertNotIn("COMSOLQ_REFRESH_CONTRACT", calls[0].kwargs["env"])
            else:
                self.assertEqual(selection["status"], "partial")
            if not passed:
                self.assertIn({"name": "typescript", "status": "blocked"}, history.steps)

    def test_host_specific_parent_cases_are_required_even_in_regression(self):
        windows = self.full(windows=True)
        rust = next(call for call in windows.run.call_args_list if call.args[0] == "rust")
        required = rust.kwargs["required"]
        self.assertFalse(any(name.endswith(("::child", "::stand_in")) for name in required))
        with patch.object(host, "WINDOWS", True), quiet(), \
                patch.object(checks, "relay", output(0, "test runs::worker::other ... ok")):
            history = History()
            test.execute(history, "runs", [])
            self.assertEqual(history.steps[0]["status"], "failed")
            for name in required:
                self.assertIn(name, history.text.getvalue())
        for name in ("runs-windows", "runs-linux"):
            selection = test.plan([], checks=[name], platform="darwin")
            history = Mock(steps=[], wrong=0, returncode=0, log=None)
            test.run_checks(history, [], selection, {})
            self.assertEqual(selection["status"], "partial")
            history.run.assert_not_called()
            self.assertEqual(history.steps, [{"name": name, "status": "deferred"}])

    def test_python_selection_requires_a_real_pass(self):
        for lines in ([], ["Ran 0 tests in 0.001s"], ["Ran 1 test in 0.001s", "OK (skipped=1)"]):
            history = History()
            with quiet(), patch.object(checks, "relay", output(0, *lines)):
                test.execute(history, "bridge-folders", [])
            self.assertEqual(history.steps[0]["status"], "failed")

    def test_missing_replay_program_fails_before_cargo(self):
        for case in (host.replay_tests, host.live_pages):
            history = Mock()
            with patch.object(host, "replay_program", return_value=(None, ["missing"])):
                case(history)
            history.run.assert_not_called()
            self.assertEqual(history.inspect.call_args.args[2](), ["missing"])

    def test_live_pages_requires_its_case(self):
        history = Mock()
        with patch.object(host, "replay_program", return_value=(Path("replay"), [])), \
                patch.object(host, "DEBUG", Path(__file__).parent):
            host.live_pages(history)
        args, kwargs = history.run.call_args
        self.assertEqual(args[-2:], ("--ignored", host.LIVE_CASE))
        self.assertEqual(kwargs["filters"], [host.LIVE_CASE])

    def full(self, windows=False, passed=lambda name: True):
        history = Mock(steps=[])
        history.run.side_effect = lambda name, *args, **kwargs: passed(name)
        with scratch("comsol-runner", "host-") as root:
            (Path(root) / "frontend/windows/node_modules").mkdir(parents=True)
            with patch.object(host, "WINDOWS", windows), patch.object(host, "MAC", False), \
                    patch.object(host, "ROOT", Path(root)), patch.object(host, "replay_tests"), \
                    patch.object(host, "live_pages"):
                host.project(history, False)
        return history

    def test_full_run_has_one_rules_pass_and_one_typescript_pass(self):
        history = self.full(windows=True)
        inspected = [call.args[0] for call in history.inspect.call_args_list]
        self.assertEqual(inspected, ["pages", "crates", "colours", "links", "example", "command"])
        steps = [call.args[0] for call in history.run.call_args_list]
        self.assertEqual(len(steps), len(set(steps)))
        self.assertLess(steps.index("windows-rust"), steps.index("vite"))
        self.assertNotIn("typescript", steps)
        rust = history.run.call_args_list[steps.index("rust")].args
        self.assertEqual(rust[-2:], ("--exclude", "comsol-runner-windows"))
        self.assertIn("workflow-execution", steps)
        self.assertNotIn("bridge-folders", steps)
        failed = self.full(windows=True, passed=lambda name: name != "windows-rust")
        self.assertIn({"name": "vite", "status": "blocked"}, failed.steps)
        self.assertNotIn("vite", [call.args[0] for call in failed.run.call_args_list])

    def test_failed_replay_build_blocks_its_dependants(self):
        history = self.full(passed=lambda name: name != "replay")
        self.assertEqual(history.steps, [{"name": name, "status": "blocked"}
                                         for name in ("replay-tests", "live-pages", "jobs", "bridge")])
        steps = [call.args[0] for call in history.run.call_args_list]
        self.assertIn("database", steps)
        self.assertNotIn("jobs", steps)


class Recorded:
    """A run record that keeps its steps in memory and writes nothing."""

    def __init__(self):
        self.run_id = "run-" + "a" * 32
        self.steps, self.wrong, self.returncode, self.log = [], 0, 0, None
        self.finished = None

    def update(self, **fields):
        pass

    def finish(self, status, **fields):
        self.finished = status

    def report(self):
        return list(self.steps)

    def say(self, what, problems, seconds=None):
        self.wrong += len(problems)


class Reporting(unittest.TestCase):
    """What a queued run tells Builder: its selection first, then one outcome per selected step."""

    def setUp(self):
        folder = scratch("comsol-runner", "report-")
        self.folder = Path(folder.__enter__())
        self.addCleanup(folder.__exit__, None, None, None)
        self.target = self.folder / "selection.json"
        self.started = []
        self.finish = Mock()

    def step(self, name, status="passed"):
        def run(history, *args):
            # Nothing may run before the selection is on disk.
            self.started.append((name(*args) if callable(name) else name, self.target.exists()))
            history.steps.append({"name": self.started[-1][0], "status": status})
            return status == "passed"
        return run

    def main(self, *args, env=None, cargo=None, execute=None, worker=True):
        environment = {"RUN_HISTORY_SOURCE": "claude", **({"BUILDER_QUEUE_WORKER": "1"} if worker else {}),
                       **(env if env is not None else {selection.VARIABLE: str(self.target)})}
        self.record = Recorded()
        cargo = cargo or self.step(lambda process: process["name"])
        execute = execute or self.step(lambda name, paths: name)
        with patch.dict(os.environ, environment), patch.object(test, "dispatch", return_value=self.finish), \
                patch.object(test, "recorded_run", return_value=nullcontext(self.record)) as recorded, \
                patch.object(test, "run_cargo", side_effect=cargo), patch.object(test, "execute", side_effect=execute), \
                patch("sys.stdout", io.StringIO()) as output:
            if not worker:
                # This file also runs inside a queued worker.
                os.environ.pop("BUILDER_QUEUE_WORKER", None)
            code = test.main(["run", *args])
            self.assertNotIn(selection.VARIABLE, os.environ)
        self.recorded = recorded
        return code, json.loads(output.getvalue())

    def preview(self, *args):
        with patch("sys.stdout", io.StringIO()) as output:
            self.assertEqual(test.main(["plan", *args]), 0)
        return json.loads(output.getvalue())["selection"]

    def test_the_selection_is_written_first_and_each_step_reports_once(self):
        args = ("--paths", "backend/engine/src/schedule/mod.rs")
        code, result = self.main(*args)
        self.assertEqual((code, result["status"]), (0, "passed"))
        self.assertEqual(self.started, [("engine", True), ("schedule", True)])
        self.assertEqual(json.loads(self.target.read_bytes()), self.preview(*args))
        self.finish.assert_called_once_with("passed", self.record.run_id, review=False, outcomes=[
            {"id": "engine", "state": "passed"}, {"id": "schedule", "state": "passed"}])

    def test_without_the_variables_the_receipt_is_unchanged(self):
        for env, worker in (({}, True), ({selection.VARIABLE: str(self.target)}, False)):
            with self.subTest(env=env, worker=worker):
                self.finish.reset_mock()
                code, _ = self.main("--paths", "backend/engine/src/schedule/mod.rs", env=env, worker=worker)
                self.assertEqual(code, 0)
                self.finish.assert_called_once_with("passed", self.record.run_id, review=False)
                self.assertFalse(self.target.exists())

    def test_an_unrecorded_selection_runs_nothing_and_leaves_no_receipt(self):
        self.target.write_text("taken", encoding="utf-8")
        for env in ({selection.VARIABLE: str(self.target)}, {selection.VARIABLE: "relative.json"}):
            with self.subTest(env=env):
                code, result = self.main("--paths", "backend/engine/src/schedule/mod.rs", env=env)
                self.assertEqual((code, result["status"]), (2, "incomplete"))
                self.assertIn("Cannot record the test selection", result["error"])
                self.assertEqual(self.started, [])
                self.recorded.assert_not_called()
                self.finish.assert_not_called()
        self.assertEqual(self.target.read_text(encoding="utf-8"), "taken")
        with patch.object(selection, "summarize", side_effect=KeyError("bug")):
            self.target.unlink()
            self.assertEqual(self.main("--paths", "README.md")[0], 2)
            self.assertFalse(self.target.exists())

    def test_refused_and_review_runs_report_no_steps_and_say_why(self):
        for path, status, review in (("backend/engine/src/files/clean/recovery.rs", "blocked", False),
                                     ("research/memory_cases.py", "blocked", False),
                                     ("nowhere/new.bin", "blocked", False), ("README.md", "skipped", True)):
            with self.subTest(path=path):
                self.target.unlink(missing_ok=True)
                self.finish.reset_mock()
                code, _ = self.main("--paths", path)
                self.assertEqual(code, int(status == "blocked"))
                self.finish.assert_called_once_with(status, None, review=review, outcomes=[])
                published = json.loads(self.target.read_bytes())
                self.assertEqual(published["steps"], [])
                self.assertTrue(published["pending"])
                self.assertEqual(self.started, [])

    def test_a_cancelled_run_reports_no_outcomes(self):
        def cancel(history, process):
            history.steps.append({"name": process["name"], "status": "cancelled"})
            raise KeyboardInterrupt
        code, result = self.main("--paths", "backend/engine/src/schedule/mod.rs", cargo=cancel)
        self.assertEqual((code, result["status"]), (130, "cancelled"))
        self.finish.assert_called_once_with("cancelled", self.record.run_id, review=False)

    def test_failed_interrupted_and_unstarted_units_never_pass(self):
        def broken(history, name, paths):
            history.steps.append({"name": name, "status": "passed"})
            raise RuntimeError("First `npm ci` in frontend/windows.")
        code, result = self.main("--paths", "docs/agents/TipSweep.java", execute=broken,
                                 cargo=self.step(lambda process: process["name"], "failed"))
        self.assertEqual(result["status"], "failed")
        self.assertEqual(self.finish.call_args.kwargs["outcomes"], [
            {"id": "engine submission", "state": "failed"}, {"id": "links", "state": "failed"},
            {"id": "scenarios", "state": "skipped"}])

    def test_a_regression_that_did_not_really_run_is_not_passed(self):
        paths = ("--paths", "backend/engine/src/files/clean/recovery.rs", "--node", "release")
        with patch.object(host, "project") as project:
            code, result = self.main(*paths, execute=test.execute)
        project.assert_called_once()
        # The native status only counts problems. The outcome shows that nothing ran.
        self.assertEqual((code, result["status"]), (0, "passed"))
        self.assertEqual(self.finish.call_args.kwargs["outcomes"], [{"id": "regression", "state": "skipped"}])

        def partly(history, rules_only):
            history.steps.append({"name": "pages", "status": "passed"})
            raise RuntimeError("First `npm ci` in frontend/windows.")
        self.target.unlink()
        with patch.object(host, "project", side_effect=partly):
            self.main(*paths, execute=test.execute)
        self.assertEqual(self.finish.call_args.kwargs["outcomes"], [{"id": "regression", "state": "failed"}])

    def test_states_follow_the_history_steps_of_each_unit(self):
        steps = [{"status": status} for status in ("passed", "skipped", "failed", "passed", "blocked", "cancelled")]
        for span, expected in ((None, "skipped"), ([0, None], "failed"), ([1, 1], "skipped"), ([0, 1], "passed"),
                               ([0, 2], "partial"), ([0, 3], "failed"), ([4, 5], "blocked"), ([3, 6], "cancelled"),
                               ([1, 2], "skipped")):
            self.assertEqual(selection.state(steps, span), expected, span)

    def test_a_consumer_blocked_at_run_time_reports_blocked(self):
        result = test.plan(["frontend/windows/src/shared/contract.ts"], platform="win32")
        history, spans = Recorded(), {}
        summary = {"steps": [{"id": unit["id"]} for unit in test.schedule(result, [])]}
        with patch.object(test, "run_cargo", side_effect=self.step("contract", "failed")), \
                patch.object(test, "execute", side_effect=self.step(lambda name, paths: name)):
            test.run_checks(history, [], result, spans)
        self.assertEqual(selection.outcomes(summary, history.steps, spans), [
            {"id": "contract", "state": "failed"}, {"id": "pages-apart", "state": "passed"},
            {"id": "typescript", "state": "blocked"}])
        self.assertEqual(list(spans), ["contract", "pages-apart", "typescript"])


class Lab(unittest.TestCase):
    @contextmanager
    def lab(self, command):
        audit = Mock()
        audit.verify.return_value = {"states": {}, "attempts": 0}
        # Patch the lab's platform flag only. Changing os.name breaks pathlib and tempfile on Windows.
        with scratch("comsol-runner", "lab-") as folder, patch.object(lab, "command", command) as mocked, \
                patch.object(lab, "Lab", MagicMock()), patch.object(lab, "flow"), patch.object(lab, "extended"), \
                patch.object(lab, "audit", audit), patch.object(lab, "os", SimpleNamespace(name="posix")), quiet():
            opts = SimpleNamespace(full=True, seed=None, mode="replay", ssh=None, allow_remote_comsol=None,
                                   soak_hours=0, output=Path(folder), pace=0.05)
            yield opts, mocked, Path(folder)

    def history(self):
        steps = []

        @contextmanager
        def step(name, kind="test"):
            item = {"name": name, "status": "running"}
            steps.append(item)
            try:
                yield item
            except BaseException:
                item["status"] = "failed"
                raise
            item["status"] = "passed"
        return SimpleNamespace(step=step), steps

    def test_full_lab_runs_the_project_step_once_before_the_build(self):
        history, steps = self.history()
        with self.lab(Mock()) as (opts, command, _):
            lab.run_scenarios(opts, ["queue"], [], [], history)
        commands = [call.args for call in command.call_args_list]
        self.assertEqual(commands.count(lab.PROJECT), 1)
        self.assertEqual(commands[0], lab.PROJECT)
        self.assertEqual([step["name"] for step in steps][:2], ["project", "build"])

    def test_failed_project_step_fails_the_lab(self):
        history, steps = self.history()
        error = subprocess.CalledProcessError(1, lab.PROJECT)
        with self.lab(Mock(side_effect=error)) as (opts, command, folder):
            with self.assertRaises(subprocess.CalledProcessError):
                lab.run_scenarios(opts, ["queue"], [], [], history)
            (status,) = folder.glob("*/status.json")
            self.assertEqual(json.loads(status.read_text("utf-8"))["status"], "failed")
        self.assertEqual(steps, [{"name": "project", "status": "failed"}])
        command.assert_called_once_with(*lab.PROJECT)


if __name__ == "__main__":
    from builder.direct import suite
    suite("workflow")
