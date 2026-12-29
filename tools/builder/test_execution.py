"""Execution contracts of the runner: case results, filter evidence and grouped Cargo processes.

Small fake outputs only. Nothing here starts Cargo, a build, an engine or a lab.
"""

from contextlib import contextmanager
import io
import json
import subprocess
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import MagicMock, Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from builder import checks, diagnostics, host, lab, test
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
        result = {"checks": ["adapter", "files", "memory", "operations", "replay"]}
        with patch.object(test, "run_cargo") as cargo:
            self.assertEqual(test.run_checks(history, [], result), 1)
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
    def test_replay_runs_only_ignored_replay_cases_with_evidence(self):
        history = Mock()
        with patch.object(host, "replay_program", return_value=(Path("replay"), [])):
            host.replay_tests(history)
        args, kwargs = history.run.call_args
        tail = list(args[args.index("--") + 1:])
        self.assertEqual(tail, ["--ignored", *host.REPLAY_CASES])
        self.assertTrue(all(case.endswith("::replay_") for case in host.REPLAY_CASES))
        self.assertEqual(list(kwargs["filters"]), list(host.REPLAY_CASES))
        self.assertEqual(kwargs["env"]["COMSOLQ_REPLAY"], "replay")
        self.assertIn("COMSOLQ_HOME", kwargs["env"])
        # The listing guard runs first, in the same private home.
        self.assertEqual(history.inspect.call_args.args[0], "replay-list")

    def test_ignored_replay_case_outside_the_prefixes_is_named(self):
        listing = "\n".join([
            "runs::worker::tests::replay_reads_logs: test", "gateway::tests::replay_fetch: test",
            "runs::worker::size::measure_one: test", "runs::worker::size::tests: test",
            "files::tests::replay_new_case: test", "3 tests, 0 benchmarks",
            "shared::doors::replay_door: test", "queue::replay_helper: bench"])
        self.assertEqual(host.unlisted_replay(listing), ["files::tests::replay_new_case"])
        self.assertEqual(host.unlisted_replay("0 tests, 0 benchmarks\n"), [])
        done = subprocess.CompletedProcess([], 0, stdout=listing, stderr="")
        with patch.object(host.subprocess, "run", return_value=done) as run:
            problems = host.replay_listed({})
        self.assertEqual(run.call_args.args[0][-3:], ["--", "--ignored", "--list"])
        self.assertEqual(len(problems), 1)
        self.assertIn("files::tests::replay_new_case", problems[0])
        failed = subprocess.CompletedProcess([], 101, stdout="", stderr="error: could not compile")
        with patch.object(host.subprocess, "run", return_value=failed):
            self.assertIn("could not compile", host.replay_listed({})[0])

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

    def test_failed_replay_build_blocks_its_dependants(self):
        history = self.full(passed=lambda name: name != "replay")
        self.assertEqual(history.steps, [{"name": name, "status": "blocked"}
                                         for name in ("replay-tests", "live-pages", "jobs", "bridge")])
        steps = [call.args[0] for call in history.run.call_args_list]
        self.assertIn("database", steps)
        self.assertNotIn("jobs", steps)


class Lab(unittest.TestCase):
    @contextmanager
    def lab(self, command):
        audit = Mock()
        audit.verify.return_value = {"states": {}, "attempts": 0}
        # Skip the Windows-only steps through the lab's own os name. Patching os.name itself breaks
        # pathlib and tempfile on Windows.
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
