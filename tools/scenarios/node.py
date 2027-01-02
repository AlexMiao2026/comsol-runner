"""Local and SSH helpers both use this private node. No login installation or normal home."""
import ctypes
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
if __name__ == "__main__":
    # The SSH supervisor uses python -I, which omits the checkout from the search path.
    sys.path.insert(0, str(ROOT / "tools"))
from scratch import scratch

TARGET = ROOT / os.getenv("CARGO_TARGET_DIR", "target") / "test-lab"
DEBUG = TARGET / "debug"
EXE = ".exe" if os.name == "nt" else ""
NO_WINDOW = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0


def require(ok, detail):
    if not ok:
        raise AssertionError(str(detail))


def digest(file):
    with file.open("rb") as stream:
        checksum = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(chunk)
        return checksum.hexdigest()


def atomic(path, text):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(text, encoding="utf-8")
    tmp.replace(path)


def alive(pid, created=None):
    require(pid > 1, "Invalid task PID")
    if os.name == "nt":
        win = ctypes.WinDLL("kernel32", use_last_error=True)
        win.OpenProcess.restype = ctypes.c_void_p
        handle = win.OpenProcess(0x101000, False, pid)
        if not handle:
            if ctypes.get_last_error() == 87:
                return False
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            result = win.WaitForSingleObject(ctypes.c_void_p(handle), 0)
            require(result in (0, 258), "Cannot observe process")
            if result != 258 or created is None:
                return result == 258
            times = [ctypes.c_uint64() for _ in range(4)]
            if not win.GetProcessTimes(ctypes.c_void_p(handle), *(ctypes.byref(t) for t in times)):
                raise ctypes.WinError(ctypes.get_last_error())
            return times[0].value == created
        finally:
            win.CloseHandle(ctypes.c_void_p(handle))
    try:
        os.kill(pid, 0)
        if created is not None and sys.platform == "darwin":
            info = subprocess.run(["ps", "-p", str(pid), "-o", "lstart="], capture_output=True,
                                  env={**os.environ, "LC_ALL": "C"}, text=True, timeout=5)
            if info.returncode == 1 and not info.stdout.strip():
                return False
            info.check_returncode()
            start = time.strptime(info.stdout.strip(), "%a %b %d %H:%M:%S %Y")
            return int(time.mktime(start)) == created // 1_000_000
        return True
    except ProcessLookupError:
        return False


def leaf(name):
    require(name and name not in (".", "..") and Path(name).name == name and ":" not in name, name)
    return name


class Node:
    def __init__(self, role, mode, parent=None):
        require(role in ("q", "h") and mode in ("solver", "replay"), "Invalid lab mode")
        self.mode = mode
        self.root = parent if parent is not None else Path(scratch("comsol-runner", "cq48-", create=tempfile.mkdtemp))
        self.created = self.root.lstat() if parent is None else None
        # The Rust lab checks this exact parent against the child process's temp directory.
        self.temp = self.root.parent
        self.home = self.root / role
        self.home.mkdir()
        self.project = self.root / ("fan-noise" if role == "q" else "snap-clip")
        self.project.mkdir()
        (self.project / "AGENTS.md").touch()
        self.env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "PATH", "SystemDrive") if k in os.environ}
        self.env.update(HOME=str(self.root), USERPROFILE=str(self.root), TEMP=str(self.temp), TMP=str(self.temp),
                        TMPDIR=str(self.temp), COMSOLQ_HOME=str(self.home), COMSOLQ_LAB=mode)
        self.cli = str(self.root / ("comsolq" + EXE))
        self.engine = self.root / ("comsolq-engine" + EXE)
        replay = self.root / ("replay" + EXE)
        if mode == "replay":
            self.env["COMSOLQ_REPLAY"] = str(replay)
        if parent is None:
            for target in [Path(self.cli), self.engine] + ([replay] if mode == "replay" else []):
                source = DEBUG / "examples" if target == replay else DEBUG
                shutil.copy(source / target.name, target)
        self.proc = None

    def command(self, args, timeout=90):
        return subprocess.run([self.cli, *map(str, args), "--json"], env=self.env, cwd=self.project,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout, encoding="utf-8",
                              creationflags=NO_WINDOW)

    def ask(self, *args, code=0, timeout=90):
        done = self.command(args, timeout)
        require(done.returncode == code, f"{args} expected {code}, got {done.returncode}: {done.stdout} {done.stderr}")
        return json.loads(done.stdout)

    def start(self):
        helper = self.home.name == "h"
        args = [self.engine] + (["--helper"] if helper else [])
        with (self.home / "stderr.log").open("ab") as stream:
            self.proc = subprocess.Popen(args, cwd=self.home, env=self.env, stdin=subprocess.DEVNULL,
                                         stdout=stream, stderr=stream, creationflags=NO_WINDOW)
        deadline = time.monotonic() + 30
        while self.proc.poll() is None and time.monotonic() < deadline:
            if helper:
                if (self.home / "helper.json").is_file() and "Helper started." in self.logs():
                    pin = json.loads((self.home / "helper.json").read_bytes())
                    require(pin["replay"] == (self.mode == "replay"), "Wrong helper mode")
                    return
            else:
                result = self.command(["engine"])
                if result.returncode == 0:
                    require(Path(json.loads(result.stdout)["home"]) == self.home, "Unexpected queue home")
                    return
            try:
                self.proc.wait(timeout=0.15)
            except subprocess.TimeoutExpired:
                continue
        raise RuntimeError(f"Engine startup failed in {self.home}: {self.logs()}")

    def stop(self):
        if self.proc is None:
            return
        proc, self.proc = self.proc, None
        try:
            require(proc.poll() is None, f"Engine exited early: {self.logs()}")
            self.ask("engine", "stop", timeout=20)
            require(proc.wait(timeout=20) == 0, self.logs())
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)

    def logs(self):
        return "\n".join(p.read_text("utf-8", errors="replace")[-16000:]
                         for p in (self.home / "engine.log", self.home / "stderr.log") if p.exists())

    def put(self, name, text):
        file = self.project / leaf(name)
        file.write_bytes(text.encode("utf-8"))
        return digest(file)

    def files(self, folder):
        base = self.project / leaf(folder)
        return {f.relative_to(base).as_posix(): digest(f) for f in base.rglob("*") if f.is_file()}

    def saved(self, folder):
        model, = (self.project / leaf(folder)).glob("*-result_store.mph")
        return model.relative_to(self.project).as_posix()

    def ready(self, pid, tag, number):
        if self.mode == "solver":
            return [tag, 0] if len(list(self.home.glob(f"entered-{int(tag)}-*.gate"))) >= number else None
        name = self.home / f"ready-{int(tag)}-{int(pid)}"
        if not name.exists():
            return None
        data = name.read_text("ascii").split()
        return list(map(int, data)) if len(data) == 2 else None

    def release(self, number):
        (self.home / f"release-{int(number)}").touch()

    def request(self, pid):
        require(self.mode == "replay" and self.ready(pid, 40, 1)[0] == 40, "No oversized test process")
        atomic(self.home / "pressure", "stop")
        atomic(self.home / f"sample-{int(pid)}", "request")

    def killed(self, pid):
        (self.home / "pressure").unlink(missing_ok=True)
        (self.home / f"sample-{int(pid)}").unlink(missing_ok=True)
        return int((self.home / f"killed-{int(pid)}").read_text("ascii"))

    def receipts(self):
        require(not (self.home / "runner.db").exists(), "Helper created a second queue")
        root = self.home / "jobs/.remote"
        return {p.name: sorted(f.name for f in p.rglob("*") if f.is_file()) for p in root.glob("*") if p.is_dir()}

    def journal(self, job):
        for path in (self.home / "jobs/.remote").glob("*/order.json"):
            if json.loads(path.read_bytes())["id"] == job:
                data = path.with_name("events.jsonl").read_bytes()
                lines = [json.loads(line) for line in data.split(b"\n")[:-1]]
                require([r["sequence"] for r in lines] == list(range(1, len(lines) + 1)), "Missing helper event")
                return {"key": path.parent.name, "events": len(lines),
                        "ended": bool(lines and "End" in lines[-1]["update"])}
        raise AssertionError(f"Helper discarded {job} before acknowledgement")

    def living(self, pids):
        # A long soak can reuse an exited solver's PID for an unrelated process.
        identities = [entry if isinstance(entry, list) else [entry, None] for entry in pids]
        return [pid for pid, created in identities if alive(int(pid), created)]

    def clean(self):
        root = self.root.resolve(strict=True)
        require(root == self.root and root.parent == self.temp and root.name.startswith("cq48-"), root)
        require(self.created is not None and os.path.samestat(self.created, root.lstat()), "Not the original test folder")
        require(self.proc is None and not self.root.is_symlink(), "Still in use")
        shutil.rmtree(root)


def serve(mode):
    node = Node("h", mode)
    try:
        node.start()
        print(json.dumps({"root": str(node.root)}), flush=True)
        for line in sys.stdin:
            request = json.loads(line)
            action, args, options = request
            if action == "finish":
                node.stop()
                if args[0]:
                    node.clean()
                print(json.dumps({"ok": True}), flush=True)
                return
            try:
                require(action in ("put", "ready", "release", "files", "receipts", "journal", "logs", "living",
                                   "ask", "saved", "request", "killed"),
                        "Unknown helper action")
                result = getattr(node, action)(*args, **options)
                reply = {"ok": result}
            except Exception as exc:
                reply = {"error": str(exc)}
            print(json.dumps(reply), flush=True)
    finally:
        node.stop()


if __name__ == "__main__":
    serve(sys.argv[1])
