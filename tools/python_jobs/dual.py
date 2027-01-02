"""Run a command against a private Windows queue and a Mac helper with real Python workers.

Prepare the test-lab binaries in both checkouts first. Run under a Windows CPU limit.
The command after -- receives the private CLI and machine IDs through {cli}, {local}
and {remote}. Its {root} is the evidence directory, outside the temporary homes.
"""

import argparse
import json
import os
from pathlib import Path, PurePosixPath
import queue
import re
import shlex
import shutil
import subprocess
import sys
import threading
import time

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from scenarios.lab import Lab
from scenarios.node import Node, atomic, require
from scenarios.remote import Remote, bridge_command


def register(node, python):
    require(python.is_absolute() and python.is_file(), f"Expected an installed interpreter at {python}")
    # Resolving the executable symlink would bypass the virtual environment on a Mac.
    atomic(node.home / "python.json", json.dumps({"default": str(python)}))


def supervise(python):
    require(sys.platform == "darwin", "The helper must run on a Mac")
    helper = Node("h", "solver")
    try:
        register(helper, python)
        helper.start()
        print(json.dumps({"root": str(helper.root)}), flush=True)
        for line in sys.stdin:
            action, args, options = json.loads(line)
            if action == "finish":
                helper.stop()
                require(not (helper.home / "runner.db").exists(), "Helper created a second queue")
                if args[0]:
                    helper.clean()
                print(json.dumps({"ok": True}), flush=True)
                return
            require(action == "logs" and not args and not options, "Unexpected helper request")
            print(json.dumps({"ok": helper.logs()}), flush=True)
    finally:
        helper.stop()


class PythonRemote(Remote):
    """Register the interpreter before the helper's first environment report."""

    def __init__(self, options):
        ssh = shutil.which("ssh")
        require(ssh, "SSH client missing")
        config = os.environ.get("COMSOLQ_LAB_SSH_CONFIG")
        route = ["-F", os.path.abspath(config)] if config else []
        self.base = [ssh, *route, "-T", "-a", "-x", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
                     "-oUpdateHostKeys=no", "-oClearAllForwardings=yes", "-oPermitLocalCommand=no",
                     "-oConnectTimeout=8", "-oServerAliveInterval=15", "-oServerAliveCountMax=3", "--", options.ssh]
        target = [f"CARGO_TARGET_DIR={options.remote_target_dir}"] if options.remote_target_dir else []
        start = shlex.join(["env", *target, "python3", "-I", "-B", "-u", "tools/python_jobs/dual.py",
                            "--supervise", options.remote_python])
        limit = f"ulimit -S -t {options.timeout} && exec "
        command = f"cd {shlex.quote(options.checkout)} && {limit}{start}"
        self.process = subprocess.Popen([*self.base, command], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        text=True, encoding="utf-8")
        self.answers = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        try:
            self.root = self.response(60)["root"]
            self.bridge = limit + bridge_command(self.root)
        except BaseException:
            self.process.stdin.close()
            try:
                self.process.wait(timeout=35)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
            raise


class PythonLab(Lab):
    def start(self):
        register(self.q, self.options.local_python)
        self.h = PythonRemote(self.options)
        self.trace("Helper started", path=self.h.root)
        shutil.copy(TOOLS / "scenarios/link.py", self.root)
        atomic(self.root / "link.json", json.dumps(self.h.link()))
        self.q.start()
        local, = self.q.ask("machine")["machines"]
        self.machines = {"q": local["id"], "h": "lab"}
        self.q.ask("machine", "add", "Lab", "--ssh", "lab")
        self.wait_ready()
        for machine in self.machines.values():
            self.q.ask("machine", machine, "--cores", self.options.cores, "--memory", self.options.memory)
        hosts = {host["id"]: host for host in self.q.ask("machine")["machines"]}
        require(set(hosts) == set(self.machines.values()), hosts)
        for role, machine in self.machines.items():
            host = hosts[machine]
            folder = Path(self.root if role == "q" else self.h.root) / role / "jobs"
            require(Path(host["folder"]) == folder, "Unexpected job folder")
            require(host["online"] and not host["paused"] and host["coreLimit"] == self.options.cores
                    and host["memoryLimit"] == self.options.memory, host)
        self.trace("Both Python environments ready", machines=hosts)

    def wait_ready(self):
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            report = self.q.ask("python", timeout=10)
            environments = report["pythonEnvironments"]
            ready = set()
            for machine, entries in environments.items():
                for entry in entries:
                    require(not entry.get("error"), (machine, entry))
                    if entry["name"] == "default" and entry["version"] and entry["platform"]:
                        ready.add(machine)
            if ready == set(self.machines.values()) and self.q.ask("machine", "Lab", timeout=10)["online"]:
                atomic(self.report / "python.json", json.dumps(report, indent=2))
                return
            try:
                self.q.proc.wait(timeout=0.25)
            except subprocess.TimeoutExpired:
                continue
            raise RuntimeError(self.q.logs())
        raise TimeoutError(f"Python environments did not become ready: {environments}")

    def run_command(self):
        values = {"{cli}": self.q.cli, "{root}": str(self.options.root), "{local}": self.machines["q"],
                  "{remote}": self.machines["h"]}
        command = self.options.command[1:]
        for key, value in values.items():
            command = [arg.replace(key, value) for arg in command]
        env = {key: value for key, value in os.environ.items() if not key.startswith("COMSOLQ_")}
        env.update(self.q.env)
        env["PATH"] = str(self.root) + os.pathsep + env["PATH"]
        child = subprocess.Popen(command, env=env)
        try:
            code = child.wait(timeout=self.options.timeout)
            if code:
                raise subprocess.CalledProcessError(code, command)
        finally:
            if child.poll() is None:
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(child.pid)], timeout=15, check=True)
                child.wait(timeout=10)
        require(not self.rows("SELECT id FROM job WHERE ended_at IS NULL"), "The command left jobs unfinished")


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--supervise":
        supervise(Path(sys.argv[2]))
        return
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--ssh", default="mac", help="Trusted SSH alias for the Mac")
    parser.add_argument("--checkout", required=True, help="Mac checkout, absolute or relative to the login folder")
    parser.add_argument("--remote-target-dir", help="Mac Cargo target directory containing test-lab")
    parser.add_argument("--local-python", required=True, type=Path)
    parser.add_argument("--remote-python", required=True)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--cores", type=int, default=8, help="Maximum cores on each computer")
    parser.add_argument("--memory", type=int, default=16, help="Memory limit in GB on each computer")
    parser.add_argument("--timeout", type=int, default=1800, help="Command deadline in seconds")
    parser.add_argument("--keep", action="store_true", help="Keep private job folders and logs after success")
    parser.add_argument("command", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    if len(options.command) < 2 or options.command[0] != "--":
        parser.error("Give a command after --")
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", options.ssh):
        parser.error("Use a trusted SSH alias")
    if not options.checkout or options.checkout.startswith("-") or ".." in PurePosixPath(options.checkout).parts:
        parser.error("Invalid checkout")
    if not PurePosixPath(options.remote_python).is_absolute() or not options.local_python.is_absolute():
        parser.error("Use absolute interpreter paths")
    if min(options.cores, options.memory, options.timeout) < 1:
        parser.error("Use positive limits")
    require(sys.platform == "win32", "Start the private queue on Windows")
    from builder.direct import standalone

    options.mode = "solver"
    options.root = options.root.resolve()
    report = options.root / "dual"
    with standalone("python-dual"):
        report.mkdir(parents=True)
        with PythonLab(options, report).open() as lab:
            lab.run_command()


if __name__ == "__main__":
    main()
