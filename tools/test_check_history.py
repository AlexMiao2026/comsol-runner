"""Run the check drivers with disposable reports and no builds, queues or peers."""

from contextlib import ExitStack, nullcontext, redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
from types import SimpleNamespace
import shutil
import subprocess
import sys
import unittest
from unittest.mock import Mock, patch

import check
import check_scenarios
from builder import direct, host, lab, test
from scratch import scratch


class HistoryTests(unittest.TestCase):
    def setUp(self):
        tmp = scratch("comsol-runner", "history-")
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name).resolve()
        self.root, self.mirror = self.base / "repo", self.base / "mirror"
        self.root.mkdir()
        stack = ExitStack()
        self.addCleanup(stack.close)
        for change in (patch.object(host, "ROOT", self.root), patch.object(lab.catalog, "ROOT", self.root),
                       patch.dict(os.environ, RUN_HISTORY_DIR=str(self.mirror), RUN_HISTORY_SOURCE="ci",
                                  RUN_HISTORY_PARENT_ID="outer", CI="1", BUILDER_QUEUE_WORKER="0"),
                       patch.object(lab, "build"), patch.object(lab, "Lab"),
                       redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO())):
            stack.enter_context(change)

    def invoke(self, *args):
        with patch.object(sys, "argv", ["check_scenarios.py", *args]):
            check_scenarios.main()

    def records(self):
        self.assertEqual(os.environ["RUN_HISTORY_PARENT_ID"], "outer")
        records = {}
        for path in self.mirror.glob("*/*.json"):
            data = json.loads(path.read_bytes())
            folder = "testing" if data["kind"] == "test" else "builder"
            local = self.root / "tools" / folder / "running-history" / path.relative_to(self.mirror)
            self.assertEqual(local.read_bytes(), path.read_bytes())
            self.assertEqual(data["source"], "ci")
            self.assertEqual(data["project"], "comsolrunner")
            self.assertNotIn("private-value", json.dumps(data))
            self.assertNotIn(str(self.base), json.dumps(data))
            records[data["stage"]] = data
        return records

    def test_preview_and_rejected_solver_have_no_history(self):
        self.invoke("--group", "mix")
        with self.assertRaises(SystemExit):
            self.invoke("--run", "--ssh", "peer", "--checkout", "sample", "--allow-remote-comsol", "other")
        lab.build.assert_not_called()
        self.assertFalse(self.mirror.exists())
        self.assertFalse((self.root / "tools").exists())

    def test_scenario_execution_requires_a_known_source_before_work(self):
        for source in (None, "invalid"):
            with patch.dict(os.environ):
                if source is None:
                    os.environ.pop("RUN_HISTORY_SOURCE", None)
                else:
                    os.environ["RUN_HISTORY_SOURCE"] = source
                self.invoke("--group", "mix")
                for action in ("--build-only", "--run"):
                    with self.assertRaisesRegex(ValueError, "RUN_HISTORY_SOURCE"):
                        self.invoke(action)
        lab.build.assert_not_called()
        self.assertFalse(self.mirror.exists())
        self.assertFalse((self.root / "private").exists())

    def child(self, body, *checks):
        def execute(history, name, paths):
            history.run(name, name, sys.executable, "-B", "-X", "utf8", "-c", body)

        with patch.object(test, "execute", execute), redirect_stdout(io.StringIO()) as output, \
                redirect_stderr(io.StringIO()) as diagnostics:
            code = test.main(["run", "--check", *checks, "--mode", "direct"])
        result = json.loads(output.getvalue())
        record = self.records()["focused"]
        self.assertEqual(result["steps"], record["steps"])
        self.assertEqual(record["executionMode"], "direct")
        self.assertIsNone(record["queueRunId"])
        self.assertEqual(record["diagnosticRef"], result["diagnosticRef"])
        log = self.mirror / "comsolrunner-diagnostics" / result["diagnosticRef"]
        if os.name == "posix":
            self.assertEqual(log.stat().st_mode & 0o077, 0)
        return code, record, diagnostics.getvalue(), log.read_text("utf-8")

    def test_both_streams_and_early_failure_survive_long_output(self):
        code, record, live, log = self.child(
            "import sys\n"
            "print('warning: private-value', file=sys.stderr)\n"
            "print('Traceback fixture.py:7:4 AssertionError first')\n"
            "print('x' * 25000 + chr(20013))\n"
            "for i in range(60): print('line', i)\n"
            "print('AssertionError last', file=sys.stderr)\n"
            "print('Ran 3 tests in 0.012s', file=sys.stderr)\n"
            "print('FAILED (failures=2, skipped=1)', file=sys.stderr)\n"
            "sys.exit(7)", "workflow")
        self.assertEqual((code, record["exitCode"], record["status"]), (7, 7, "failed"))
        self.assertEqual(record["steps"][0]["results"], {"exitCode": 7, "tests": 3, "failed": 2, "skipped": 1})
        for text in (live, log):
            for marker in ("[stderr] warning: private-value", "[stdout] Traceback fixture.py:7:4",
                           "AssertionError first", "x" * 25000 + chr(20013), "line 59", "AssertionError last"):
                self.assertIn(marker, text)

    def test_success_warning_and_partial_verification(self):
        code, record, live, log = self.child("import sys; print('warning: private-value', file=sys.stderr)",
                                             "workflow", "adapter")
        self.assertEqual((code, record["status"]), (1, "partial"))
        self.assertEqual([item["status"] for item in record["steps"]], ["deferred", "passed"])
        self.assertIn("[stderr] warning: private-value", live)
        self.assertIn("[stderr] warning: private-value", log)

    @unittest.skipUnless(os.name == "posix", "POSIX signals")
    def test_child_signal_cancels_remaining_steps(self):
        code, record, _, _ = self.child("import os, signal; os.kill(os.getpid(), signal.SIGTERM)",
                                         "package", "workflow")
        self.assertEqual((code, record["exitCode"], record["signal"], record["status"]), (143, -15, 15, "cancelled"))
        self.assertEqual(len(record["steps"]), 1)
        self.assertEqual(record["steps"][0]["results"]["signal"], 15)

    def test_no_abbreviated_live_or_full_flags(self):
        for args in (("--r",), ("--run", "--f"), ("--b",),
                     ("--run", "--ssh", "peer", "--checkout", "sample", "--allow-remote", "peer")):
            with self.assertRaises(SystemExit):
                self.invoke(*args)
        lab.build.assert_not_called()
        self.assertFalse(self.mirror.exists())

    def test_direct_local_check_records_once_before_first_solve(self):
        import check_local
        os.environ.pop("RUN_HISTORY_PARENT_ID")
        with patch.object(direct, "ROOT", self.root), patch.object(check_local, "os", SimpleNamespace(name="nt")), \
                patch.object(check_local, "test_queue") as queue, patch.object(sys, "argv", ["check_local.py", "--restart"]):
            with patch.dict(os.environ, RUN_HISTORY_DIR="relative"), self.assertRaises(ValueError):
                check_local.main()
            queue.assert_not_called()
            check_local.main()
            self.assertEqual([call.args for call in queue.call_args_list], [(True,), (False,)])
            os.environ["RUN_HISTORY_PARENT_ID"] = "outer"
            check_local.main()
        self.assertEqual(len(list(self.mirror.glob("*/*.json"))), 1)
        self.assertEqual(self.records()["local-restart"]["status"], "passed")

    def test_build_only_and_startup_failure(self):
        with patch.dict(os.environ, RUN_HISTORY_DIR="relative"), self.assertRaises(ValueError):
            self.invoke("--build-only")
        lab.build.assert_not_called()
        self.invoke("--build-only")
        lab.build.assert_called_once()
        record = self.records()["lab"]
        self.assertEqual((record["kind"], record["status"]), ("build", "passed"))
        self.assertEqual(record["steps"][0]["kind"], "build")

    def test_scenario_build_preserves_process_exit(self):
        lab.build.side_effect = subprocess.CalledProcessError(19, ["private-value"])
        with patch.object(sys, "argv", ["check_scenarios.py", "--build-only"]):
            self.assertEqual(check_scenarios.cli(), 19)
        record = self.records()["lab"]
        self.assertEqual((record["status"], record["exitCode"], record["executionMode"]), ("failed", 19, "direct"))

    def test_scenario_mode_and_private_report_stay_separate(self):
        lab.Lab.return_value.open.return_value = nullcontext(Mock())
        with patch.object(lab.flow, "mix"), patch.object(
            lab.audit, "verify", return_value={"states": {}, "attempts": 20}
        ):
            self.invoke("--run", "--group", "mix", "--ssh", "private-value", "--checkout", "private-value",
                        "--allow-remote-comsol", "private-value")
        record = self.records()["solver"]
        self.assertEqual((record["tier"], record["modules"], record["target"]), ("T5", ["mix"], "ssh"))
        self.assertEqual(record["status"], "passed")
        report, = (self.root / "private/reports").glob("*/status.json")
        self.assertEqual(json.loads(report.read_bytes())["completed"], ["build", "workload"])
        self.assertEqual([s["kind"] for s in record["steps"]], ["build", "test"])

    def test_nested_nonzero_project_result_fails_the_parent(self):
        def nested(*command):
            self.assertEqual(command, (sys.executable, "-B", "tools/builder/test.py", "run", "--full"))
            with patch.object(sys, "argv", ["check.py", "--rules"]):
                code = check.main()
            self.assertEqual(code, 1)
            raise subprocess.CalledProcessError(code, command)

        with patch.object(lab, "command", nested), patch.object(host.shutil, "which", return_value=None), \
                patch.object(host, "pages_apart", return_value=["private-value"]), \
                patch.object(host, "crates", return_value=[]), patch.object(host, "colours", return_value=[]), \
                patch.object(host, "links", return_value=[]), self.assertRaises(subprocess.CalledProcessError):
            self.invoke("--run", "--full")
        records = self.records()
        outer, inner = records["replay"], records["rules"]
        self.assertEqual((outer["parentRunId"], inner["parentRunId"]), ("outer", outer["runId"]))
        self.assertEqual((outer["status"], inner["status"], inner["exitCode"]), ("failed", "failed", 1))
        for record in (outer, inner):
            self.assertEqual(record["steps"][0]["status"], "failed")
            self.assertGreaterEqual(record["steps"][0]["durationMs"], 0)
        self.assertEqual(inner["steps"][-1]["status"], "skipped")
        lab.build.assert_not_called()


class StandaloneTests(unittest.TestCase):
    def setUp(self):
        temp = scratch("comsol-runner", "aliases-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.source = Path(__file__).resolve().parents[1]
        self.env = dict(os.environ, RUN_HISTORY_DIR=str(self.root / "mirror"), RUN_HISTORY_SOURCE="ci")
        self.env.pop("RUN_HISTORY_PARENT_ID", None)
        self.copy("tools/run_history.py")

    def copy(self, relative):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(self.source / relative, path)
        return path

    def execute(self, *command, expected=0):
        done = subprocess.run(command, cwd=self.root, env=self.env, text=True, capture_output=True, timeout=12)
        self.assertEqual(done.returncode, expected, done.stderr)
        return done.stdout

    def records(self):
        rows = []
        for path in (self.root / "mirror").glob("*/*.json"):
            row = json.loads(path.read_bytes())
            kind = "builder" if row["kind"] == "build" else "testing"
            local = self.root / "tools" / kind / "running-history" / path.parent.name / path.name
            self.assertEqual(path.read_bytes(), local.read_bytes())
            self.assertNotIn("private-value", json.dumps(row))
            rows.append(row)
        return rows

    def test_standalone_suite_ignores_help_and_uses_parent(self):
        self.copy("tools/builder/queue_entry.py")
        path = self.copy("tools/builder/direct.py")
        script = path.parents[1] / "sample.py"
        script.write_text("from builder.direct import suite\nimport unittest\nclass T(unittest.TestCase):\n"
                          "    def test_sample(self): pass\nsuite('sample')\n")
        self.execute(sys.executable, "-B", script, "--help")
        self.assertEqual(self.records(), [])
        self.execute(sys.executable, "-B", script)
        self.env["RUN_HISTORY_PARENT_ID"] = "outer"
        self.execute(sys.executable, "-B", script)
        record, = self.records()
        self.assertEqual(record["results"]["tests"], 1)

    @unittest.skipUnless(sys.platform == "darwin", "Mac launcher")
    def test_mac_preview_and_failed_build(self):
        script = self.copy("frontend/mac/build.sh")
        self.execute("zsh", script, "--help")
        self.execute("zsh", script, "release", "--help", expected=2)
        self.assertEqual(self.records(), [])
        stub = self.root / "cargo"
        stub.write_text("#!/bin/sh\nexit 19\n")
        stub.chmod(0o700)
        self.env["PATH"] = str(self.root) + os.pathsep + self.env["PATH"]
        self.execute("zsh", script, "release", expected=19)
        self.env["RUN_HISTORY_PARENT_ID"] = "outer"
        self.execute("zsh", script, expected=19)
        record, = self.records()
        self.assertEqual((record["kind"], record["status"], record["modules"]), ("build", "failed", ["mac-release"]))

    @unittest.skipUnless(shutil.which("node"), "Node required for npm aliases")
    def test_windows_aliases_and_nested_tauri_hook(self):
        script = self.copy("tools/builder/windows.mjs")
        package = self.copy("frontend/windows/package.json")
        scripts = json.loads(package.read_bytes())["scripts"]
        for name in scripts:
            self.assertEqual(scripts[name], "node ../../tools/builder/windows.mjs " + name)
        for tool in ("typescript/bin/tsc", "vite/bin/vite.js", "@tauri-apps/cli/tauri.js"):
            stub = package.parent / "node_modules" / tool
            stub.parent.mkdir(parents=True, exist_ok=True)
            stub.write_text("""
console.log(JSON.stringify(process.argv.slice(2)));
if (process.argv.includes("--fail")) process.exit(17);
if (process.argv[2] === "dev" && !process.argv.includes("--help")) {
  require("node:child_process").execFileSync(process.execPath, ["../../tools/builder/windows.mjs", "vite:dev"]);
}
""")
        def invoke(*args, **kwargs):
            return self.execute("node", script, *args, **kwargs).strip()

        self.assertEqual(invoke("vite:build", "--version"), '["--version"]')
        self.assertEqual(invoke("example", "--help"), '["dev","--help"]')
        for arg in ("--preview", "--list", "--dry-run"):
            self.assertNotIn("[", invoke("vite:build", arg))
        self.assertEqual(self.records(), [])
        self.assertEqual(invoke("vite:build", "--mode", "private-value").splitlines(),
                         ['["--noEmit"]', '["build","--mode","private-value"]'])
        self.assertEqual(invoke("example"), '["dev","--","--","--example"]')
        self.assertEqual(invoke("app"), '["dev"]')
        invoke("check", "--fail", expected=17)
        self.env["RUN_HISTORY_PARENT_ID"] = "outer"
        invoke("vite:build")
        self.assertCountEqual([(r["kind"], r["modules"][0], r["status"]) for r in self.records()], [
            ("build", "vite-build", "passed"), ("build", "example", "passed"),
            ("build", "app", "passed"), ("test", "check", "failed")])


if __name__ == "__main__":
    from builder.direct import suite
    suite("history")
