"""Offline tests only. No SSH, service registration, or runner execution."""

import io
import os
import plistlib
import struct
import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

import package_helper as helper
from scratch import scratch


class Package(unittest.TestCase):
    def setUp(self):
        work = scratch("comsol-runner", "pkg-")
        self.addCleanup(work.cleanup)
        self.root = Path(work.name).resolve()
        self.bundle = self.root / "lab.cqh"
        self.app = self.root / helper.APP
        self.home = self.root / "home"
        self.home.mkdir(mode=0o700)
        self.version = "0.1.0"
        for name in helper.FILES:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(struct.pack("<IIII", 0xFEEDFACF, helper.CPU["arm64"], 0, 2))
        self.plist = self.root / helper.FILES[4]
        self.plist.write_bytes(plistlib.dumps({
            "CFBundleShortVersionString": self.version, "CFBundleExecutable": "COMSOLRunner"
        }))
        self.mock(helper.platform, "machine", "arm64")
        self.run_program = self.mock(helper.subprocess, "run", None)
        self.version_command = self.mock(helper.subprocess, "check_output", b"0.1.0\n")
        if os.name != "posix":
            self.mock(helper, "private_home", None)

    def mock(self, target, method, result):
        wrapper = patch.object(target, method, return_value=result)
        self.addCleanup(wrapper.stop)
        return wrapper.start()

    def package(self):
        checksum = helper.pack(self.root, self.app, self.bundle)
        self.assertEqual(checksum, Path(str(self.bundle) + ".sha256").read_text().strip())
        return self.bundle.read_bytes()

    def receive(self, content):
        with patch.object(helper.sys, "platform", "darwin"), patch.object(Path, "home", return_value=self.home), \
                patch.object(helper.os, "umask"), patch.dict(os.environ, {}, clear=True), \
                patch.object(helper.sys, "stdin") as input_stream, patch.object(helper.sys, "stdout"):
            input_stream.buffer = io.BytesIO(content)
            return helper.receive(self.version)

    def test_round_trip(self):
        content = self.package()
        self.assertEqual(self.receive(content), 0)
        command = self.run_program.call_args[0][0]
        self.assertEqual(command[1:-1], ["engine", "install", "--helper", "--window"])
        self.assertEqual(command[-1].name, helper.APP)
        self.assertEqual(list(self.home.iterdir()), [])

    def test_bad_headers_hashes_and_trailing_data_never_start_setup(self):
        content = self.package()
        self.run_program.reset_mock()
        bad = [b"X" * 2049, content[:-1], content + b"X", content[:-1] + b"X",
               content.replace(b"arm64", b"x86_64"), content.replace(b"0.1.0", b"9.9.9"),
               content.replace(b'"files"', b'"../path"')]
        for changed in bad:
            self.assertEqual(self.receive(changed), 42)
        self.run_program.assert_not_called()
        self.assertEqual(list(self.home.iterdir()), [])

    def test_existing_queue_or_jobs_stop_before_setup(self):
        content = self.package()
        self.run_program.reset_mock()
        for name in [".comsol-runner", "comsol-jobs"]:
            existing = self.home / name
            existing.mkdir()
            note = existing / "runner.db"
            note.write_bytes(b"untouched")
            self.assertEqual(self.receive(content), 41)
            self.assertEqual(note.read_bytes(), b"untouched")
            note.unlink()
            existing.rmdir()
        self.run_program.assert_not_called()

    def test_build_versions_architecture_and_links(self):
        self.version_command.return_value = b"other\n"
        with self.assertRaises(ValueError):
            self.package()
        self.version_command.return_value = b"0.1.0\n"
        (self.root / "comsolq").write_bytes(b"not native")
        with self.assertRaises(ValueError):
            self.package()
        self.assertFalse(self.bundle.exists())
        if os.name == "posix":
            link = self.root / "alias"
            link.symlink_to(self.plist)
            with self.assertRaises(ValueError):
                helper.checked_file(link)
            (self.home / ".comsol-runner").symlink_to(self.root / "missing")
            with self.assertRaises(ValueError):
                helper.empty_destination(self.home)


@unittest.skipUnless(sys.platform == "darwin", "Uses the system plist tools on macOS")
class Login(unittest.TestCase):
    def test_login_arguments_for_queue_and_existing_helper(self):
        installer = Path(__file__).with_name("login.zsh").resolve()
        for is_helper in (False, True):
            with self.subTest(helper=is_helper), scratch("comsol-runner", "pkg-") as temp:
                home = Path(temp).resolve() / "test home"
                runner = home / ".comsol-runner"
                runner.mkdir(parents=True)
                if is_helper:
                    (runner / "helper.json").write_text("{}")
                source = home / "Runner.app/Contents/MacOS"
                source.mkdir(parents=True)
                for name in ("COMSOLRunner", "comsolq", "comsolq-engine"):
                    (source / name).touch(mode=0o700)
                # Intercept service lookups even when a real login agent is running.
                command = 'launchctl() { [[ "$1" == print ]] || exit 70; return 1; }; source "$1"'
                subprocess.run(["/bin/zsh", "-f", "-c", command, "login-test", installer], check=True,
                               env={"HOME": str(home), "RUNNER_HOME": str(runner), "RUNNER_ACTION": "install",
                                    "RUNNER_CLI": str(source / "comsolq"), "RUNNER_WINDOW": str(source.parent.parent)})
                plist = home / "Library/LaunchAgents/org.comsolq.engine.plist"
                job = plistlib.loads(plist.read_bytes())
                args = [str(runner / "bin/comsolq-engine"), "--login"]
                if is_helper:
                    args.append("--helper")
                self.assertEqual(job["ProgramArguments"], args)
                self.assertTrue(job["RunAtLoad"])


if __name__ == "__main__":
    from builder.direct import suite
    suite("package")
