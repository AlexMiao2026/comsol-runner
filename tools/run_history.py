"""Standalone v1 recorder. Source: 0_devControl/test_support/run_history.py."""

from copy import deepcopy
from datetime import datetime, timezone
import json
import math
import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import threading
import time
import uuid


STATUSES = frozenset("running passed failed cancelled interrupted stale pending skipped blocked reused deferred partial".split())
SOURCES = frozenset("builder cli codex claude desktop hook ci unknown".split())
DEVICES = frozenset("desktop simulator emulator physical phone tablet iphone ipad android other none".split())
KINDS = ("test", "build")
ID = re.compile(r"[A-Za-z0-9_-]{1,96}")
LABEL = re.compile(r"(?!.*(?:\.\.|[: ]/| --))[A-Za-z0-9_][A-Za-z0-9_ ./:-]{0,127}")
DIGEST = re.compile(r"[0-9a-fA-F]{7,128}")
PARENT = "RUN_HISTORY_PARENT_ID"
# Python 3.12.4+ turns 0o700 into an owner and administrator ACL on Windows. Created
# from an elevated shell, that locks the user's normal processes out of the checkout.
DIRECTORY_MODE = 0o777 if os.name == "nt" else 0o700
_scope = threading.RLock()
_stack = []


def mirror_directory():
    if "RUN_HISTORY_DIR" in os.environ:
        directory = Path(os.environ["RUN_HISTORY_DIR"])
    else:
        if "BUILDER_APP_HISTORY_DIR" in os.environ:
            base = Path(os.environ["BUILDER_APP_HISTORY_DIR"])
        else:
            if sys.platform == "darwin":
                state = Path.home() / "Library/Application Support"
            elif sys.platform == "win32":
                state = Path(os.environ.get("LOCALAPPDATA", ""))
            else:
                state = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")
            base = state / "Builder General"
        directory = base / "run-history"
    if not directory.is_absolute() or ".." in directory.parts:
        raise ValueError("Expected an absolute run history directory without traversal")
    return directory


def _directory(path, *, create=True):
    current = Path(path.anchor)
    for part in path.parts[1:]:
        current /= part
        try:
            info = current.lstat()
        except FileNotFoundError:
            if not create:
                raise
            current.mkdir(mode=DIRECTORY_MODE, exist_ok=True)
            info = current.lstat()
        redirected = getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
        if redirected or not stat.S_ISDIR(info.st_mode):
            raise OSError("Refusing redirected run history directory")
    return path


def _discard(path, created, *, size=None):
    try:
        _directory(path.parent, create=False)
        current = path.lstat()
        if (stat.S_ISREG(current.st_mode) and os.path.samestat(created, current)
                and (size is None or current.st_size == size)):
            path.unlink()
    except FileNotFoundError:
        pass
    except OSError as error:
        print(f"Run history cleanup failed: {error}", file=sys.stderr)


def _lock(path):
    fd = os.open(path, os.O_RDWR | os.O_CREAT | os.O_EXCL, 0o600)
    try:
        if os.name == "nt":
            import msvcrt
            msvcrt.locking(fd, msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return fd
    except BaseException:
        _unlock(path, fd)
        raise


def _unlock(path, fd):
    try:
        owner = os.fstat(fd)
    finally:
        os.close(fd)
    _discard(path, owner, size=0)


def _write(path, payload, *, initial=False):
    _directory(path.parent)
    fd, temporary = tempfile.mkstemp(dir=path.parent, suffix=".tmp")
    temporary = Path(temporary)
    created = None
    try:
        with os.fdopen(fd, "wb") as stream:
            created = os.fstat(fd)
            stream.write(payload)
        if not initial:
            os.replace(temporary, path)
            created = None
            return
        # Publish the complete first snapshot without replacing another owner's file.
        os.link(temporary, path)
        return created
    finally:
        if created is not None:
            _discard(temporary, created)


def _matches(pattern, value):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def _valid(key, value):
    if key in ("batchId", "reusedFrom", "reason"):
        return _matches(ID, value)
    if key in ("target", "stage", "tier", "name"):
        return _matches(LABEL, value)
    if key == "device":
        return isinstance(value, str) and value in DEVICES
    if key == "modules":
        return isinstance(value, list) and all(_matches(LABEL, name) for name in value)
    if key == "exitCode":
        return value is None or type(value) is int
    if key == "durationMs":
        return value is None or (type(value) is int and value >= 0)
    if key == "results":
        return isinstance(value, dict) and all(
            _matches(ID, k) and type(n) is int and n >= 0 for k, n in value.items())
    if key == "resources":
        return isinstance(value, dict) and all(
            k in ("cpuSeconds", "peakMemoryMiB", "coreBudget") and
            (n is None or (type(n) in (int, float) and math.isfinite(n) and n >= 0))
            for k, n in value.items())
    if key == "revision":
        return isinstance(value, dict) and all(
            k in ("commit", "dirty", "inputFingerprint") and
            (v is None or (type(v) is bool if k == "dirty" else _matches(DIGEST, v)))
            for k, v in value.items())
    if key == "modeDecision":
        return mode_decision(value)
    if key == "steps":
        return isinstance(value, list) and all(
            isinstance(step, dict) and _valid("name", step.get("name")) and
            isinstance(step.get("status"), str) and step["status"] in STATUSES and
            step.get("kind", "test") in KINDS and
            all(k in ("name", "status", "kind") or
                (k in ("durationMs", "resources", "results", "reusedFrom") and _valid(k, v))
                for k, v in step.items()) for step in value)
    return False


def _fields(value, rules):
    return isinstance(value, dict) and value.keys() == rules.keys() and all(
        rules[key](item) for key, item in value.items())


def _choice(*allowed):
    return lambda value: (value is None and None in allowed) or (isinstance(value, str) and value in allowed)


def unreadable(character):
    """Rust char::is_control and lone surrogates, which UTF-8 cannot carry."""
    code = ord(character)
    return code < 0x20 or 0x7f <= code <= 0x9f or 0xd800 <= code <= 0xdfff


def _reasons(value):
    return isinstance(value, list) and 1 <= len(value) <= 16 and all(
        isinstance(text, str) and not any(map(unreadable, text)) and 1 <= len(text.encode()) <= 1024
        for text in value)


def mode_decision(value):
    """Builder's reader applies the same rule in src/workflow/mode.rs and refuses a run that breaks it."""
    return _fields(value, dict(
        requested=_choice(None, "standard", "quick", "direct"),
        suggested=lambda v: _fields(v, dict(mode=_choice("standard", "quick"), reasons=_reasons)),
        actual=_choice("standard", "quick", "direct"),
        difference=_choice(None, "requested", "queue worker", "CI", "no Builder queue"),
        category=_choice(None, "debug", "toolchain", "offline", "other"),
        quick=lambda v: _fields(v, dict(eligible=lambda n: type(n) is bool, reasons=_reasons))))


def _metadata(fields):
    for key, value in fields.items():
        if key in ("name", "durationMs") or not _valid(key, value):
            raise ValueError("Invalid run history metadata")
    return deepcopy(fields)


def _cpu():
    # POSIX child counters cover reaped children. Windows returns zeros for them.
    usage = os.times()
    return time.process_time() + usage.children_user + usage.children_system


def _outcome(code):
    if code == 0:
        return "passed"
    return "cancelled" if code in (-2, -15, 130, 143, 0xC000013A) else "failed"


class Run:
    """A single synchronous execution. Only pass catalog metadata, never user text."""

    def __init__(self, root, project, kind="test", **metadata):
        if not _matches(ID, project) or kind not in KINDS:
            raise ValueError("Invalid run project or kind")
        self.run_id = "run-" + uuid.uuid4().hex
        self._root = Path(root).resolve(strict=True)
        self._data = dict(schemaVersion=1, runId=self.run_id, project=project, kind=kind,
                          status="running", steps=[], durationMs=None)
        self._data.update(_metadata(metadata))
        self._fd = None

    def __enter__(self):
        if "startedAt" in self._data:
            raise RuntimeError("Cannot reuse a run")
        # The subprocess environment is process-wide. Parallel jobs need separate processes.
        if not _scope.acquire(blocking=False):
            raise RuntimeError("Overlapping run histories require separate processes")
        try:
            self._start_run()
            _stack.append(self)
        except BaseException:
            _scope.release()
            raise
        return self

    def _start_run(self):
        self._parent = os.environ.get(PARENT)
        source = os.environ.get("RUN_HISTORY_SOURCE", "cli")
        started = datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")
        self._data.update(
            startedAt=started, parentRunId=self._parent if _matches(ID, self._parent) else None,
            host={"darwin": "macos", "win32": "windows", "linux": "linux"}.get(sys.platform, "other"),
            source=source if source in SOURCES else "unknown")
        # Omit inconclusive bindings. A null link explicitly means local execution.
        queue = os.environ.get("BUILDER_QUEUE_RUN_ID")
        task = os.environ.get("BUILDER_QUEUE_TASK_ID")
        if _matches(ID, queue):
            self._data["queueRunId"] = queue
            if _matches(ID, task):
                self._data["queueTaskId"] = task
        elif queue is None and os.environ.get("BUILDER_QUEUE_WORKER") != "1":
            self._data["queueRunId"] = None
        category = "testing" if self._data["kind"] == "test" else "builder"
        project = self._root / "tools" / category / "running-history" / started[:7]
        mirror = mirror_directory() / started[:7]
        self._paths = [directory / (self.run_id + ".json") for directory in (project, mirror)]
        _directory(project)
        self._lock_path = _directory(mirror) / (self.run_id + ".lock")
        if project.samefile(mirror):
            raise ValueError("Host and project history must be separate")
        self._fd = _lock(self._lock_path)
        try:
            self._start = time.monotonic_ns()
            self._cpu = _cpu()
            self._publish(initial=True)
            os.environ[PARENT] = self.run_id
        except BaseException:
            self._release()
            raise

    def _release(self):
        _unlock(self._lock_path, self._fd)
        self._fd = None

    def _publish(self, initial=False):
        payload = (json.dumps(self._data, allow_nan=False, separators=(",", ":")) + "\n").encode()
        if initial:
            project, mirror = self._paths
            created = _write(mirror, payload, initial=True)
            try:
                _write(project, payload, initial=True)
            except BaseException:
                _discard(mirror, created, size=len(payload))
                raise
            return
        for path in self._paths:
            try:
                _write(path, payload)
            except OSError as error:
                print(f"Run history write failed for {path}: {error}", file=sys.stderr)

    def _check_active(self):
        if self._fd is None or self._data["status"] != "running":
            raise RuntimeError("Run is not active")

    def update(self, **fields):
        self._check_active()
        self._data.update(_metadata(fields))
        self._publish()

    def finish(self, status, **fields):
        self._check_active()
        if status not in STATUSES or status == "running":
            raise ValueError("Invalid terminal run status")
        self._data.update(_metadata(fields))
        self._data.update(status=status, durationMs=(time.monotonic_ns() - self._start) // 1_000_000)
        for step in self._data["steps"]:
            if step["status"] == "running":
                step["status"] = "cancelled" if status == "cancelled" else "interrupted"
        if os.name == "posix":
            self._data.setdefault("resources", {}).setdefault("cpuSeconds", round(_cpu() - self._cpu, 6))
        self._publish()

    def __exit__(self, exc_type, exc, traceback):
        if not _stack or _stack[-1] is not self:
            raise RuntimeError("Run contexts must exit in reverse order")
        try:
            if self._data["status"] == "running":
                if exc_type is None:
                    self.finish("passed")
                elif isinstance(exc, KeyboardInterrupt):
                    self.finish("cancelled")
                elif isinstance(exc, SystemExit):
                    code = 0 if exc.code is None else exc.code if isinstance(exc.code, int) else 1
                    self.finish(_outcome(code), exitCode=int(code))
                else:
                    self.finish("failed")
        finally:
            if self._parent is None:
                os.environ.pop(PARENT, None)
            else:
                os.environ[PARENT] = self._parent
            try:
                self._release()
            finally:
                _stack.pop()
                _scope.release()


def require_caller():
    if os.environ.get("RUN_HISTORY_SOURCE") not in SOURCES - {"unknown"}:
        raise ValueError("Set RUN_HISTORY_SOURCE to codex, claude, cli, desktop, hook, ci or builder")


def main(argv):
    import argparse
    import subprocess

    parser = argparse.ArgumentParser(description="Record one direct local execution after --")
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--project", required=True)
    parser.add_argument("--kind", choices=KINDS, default="test")
    parser.add_argument("--tier")
    parser.add_argument("--module", action="append", dest="modules")
    boundary = argv.index("--") if "--" in argv else len(argv)
    args = vars(parser.parse_args(argv[:boundary]))
    command = argv[boundary + 1:]
    if not command:
        parser.error("expected -- followed by a command")
    if args["tier"] is not None and not _matches(ID, args["tier"]):
        parser.error("expected a tier identifier")
    for module in args["modules"] or ():
        if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_./-]{0,127}", module) or ".." in module:
            parser.error("expected a module identifier")
    executable = Path(command[0]).stem.lower()
    tools = ("python", "python3", "py", "cargo", "node", "npm", "pnpm", "pytest", "swift", "xcodebuild")
    name = executable if executable in tools else "direct"
    args["steps"] = [{"name": name, "status": "running"}]
    try:
        require_caller()
        with Run(**{k: v for k, v in args.items() if v is not None}) as run:
            try:
                code = subprocess.call(command, cwd=args["root"])
            except KeyboardInterrupt:
                code = 130
            except OSError as error:
                print(f"Cannot launch command: {error}", file=sys.stderr)
                code = 127 if isinstance(error, FileNotFoundError) else 126
            status = _outcome(code)
            run.finish(status, exitCode=code, steps=[{"name": name, "status": status}])
            return code if code >= 0 else 128 - code
    except KeyboardInterrupt:
        return 130
    except (ValueError, OSError) as error:
        print(f"Cannot initialize run history: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
