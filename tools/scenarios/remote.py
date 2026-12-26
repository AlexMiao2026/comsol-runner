"""Use a second checkout and an already trusted SSH alias. Never install a service."""
import json
import os
import queue
import re
import shlex
import shutil
import subprocess
import threading

from .node import require


def bridge_command(root):
    parent = r"(?:/Volumes/APFS/AI testing|/Users/[A-Za-z0-9_][A-Za-z0-9_.-]*/Code/0_temporary/testing)"
    require(re.fullmatch(parent + r"/comsol-runner/cq48-[a-z0-9_]{8}", root), "Invalid temporary folder")
    return shlex.join(["env", f"COMSOLQ_HOME={root}/h", f"{root}/comsolq", "bridge"])


class Remote:
    def __init__(self, alias, checkout, mode):
        require(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", alias), "Use a trusted SSH alias")
        require(re.fullmatch(r"[a-zA-Z0-9_./-]+", checkout) and ".." not in checkout.split("/"), "Invalid checkout")
        ssh = shutil.which("ssh")
        require(ssh, "SSH client missing")
        # The supervisor and reconnecting bridge need the same route, even without local DNS.
        config = os.environ.get("COMSOLQ_LAB_SSH_CONFIG")
        route = ["-F", os.path.abspath(config)] if config else []
        self.base = [ssh, *route, "-T", "-a", "-x", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
                     "-oUpdateHostKeys=no", "-oClearAllForwardings=yes", "-oPermitLocalCommand=no",
                     "-oConnectTimeout=8", "-oServerAliveInterval=15", "-oServerAliveCountMax=3", "--", alias]
        command = f"cd {shlex.quote(checkout)} && exec python3 -I -u tools/scenarios/node.py {mode}"
        self.process = subprocess.Popen([*self.base, command], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        text=True, encoding="utf-8")
        self.answers = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        try:
            self.root = self.response(60)["root"]
            self.bridge = bridge_command(self.root)
        except BaseException:
            self.process.kill()
            self.process.wait()
            raise

    def read(self):
        for line in self.process.stdout:
            self.answers.put(line)
        self.answers.put(None)

    def response(self, timeout):
        line = self.answers.get(timeout=timeout)
        require(line, "The helper supervisor disconnected")
        result = json.loads(line)
        require("error" not in result, result.get("error"))
        return result

    def link(self):
        # Windows OpenSSH exits with code 255 before printing errors without ProgramData.
        client = {k: os.environ[k] for k in ("HOME", "USERPROFILE", "SSH_AUTH_SOCK", "PROGRAMDATA") if k in os.environ}
        # The bridge only opens the private helper socket. It cannot start another queue.
        return {"ssh": [*self.base, self.bridge], "client": client}

    def call(self, action, *args, **opts):
        self.process.stdin.write(json.dumps([action, args, opts]) + "\n")
        self.process.stdin.flush()
        return self.response(opts.get("timeout", 90) + 20)["ok"]

    def __getattr__(self, action):
        if action not in ("put", "ready", "release", "files", "receipts", "journal", "logs", "living",
                          "ask", "saved", "request", "killed"):
            raise AttributeError(action)
        return lambda *args, **opts: self.call(action, *args, **opts)

    def close(self, clean):
        try:
            self.call("finish", clean)
            require(self.process.wait(timeout=15) == 0, "SSH supervisor failed")
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait()
