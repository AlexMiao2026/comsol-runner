"""Measure idle engine CPU time and warm command round trips on Windows.

Run alone after a build. Each run uses a new temporary database and home.
Command times include CLI startup and communication with the engine.
"""

import argparse
import ctypes
import json
import os
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from backend.engine.database import check


def cpu_ms(pid):
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = ctypes.c_void_p
    process = ctypes.c_void_p(kernel.OpenProcess(0x1000, False, pid))  # PROCESS_QUERY_LIMITED_INFORMATION
    if not process:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        # Each FILETIME holds a count of 100 ns intervals.
        created, ended, system, user = (ctypes.c_uint64() for _ in range(4))
        if not kernel.GetProcessTimes(process, *(ctypes.byref(t) for t in (created, ended, system, user))):
            raise ctypes.WinError(ctypes.get_last_error())
        return (system.value + user.value) / 10_000
    finally:
        kernel.CloseHandle(process)


def idle(engine):
    before = cpu_ms(engine.pid)
    start = time.perf_counter()
    try:
        engine.wait(timeout=5)
    except subprocess.TimeoutExpired:
        elapsed = time.perf_counter() - start
        print(f"Idle engine, no watchers: {cpu_ms(engine.pid) - before:.2f} ms CPU in {elapsed:.2f} s")
    else:
        raise RuntimeError("The engine stopped during the idle measurement.")


def wait_for_engine(engine, command):
    # The engine can still be opening its socket. A greeting alone asks for no state.
    deadline = time.monotonic() + 10
    while True:
        try:
            command("engine")
            return
        except subprocess.CalledProcessError as error:
            if error.returncode != 5 or engine.poll() is not None or time.monotonic() >= deadline:
                raise


def measure(folder, home):
    env = {key: value for key, value in os.environ.items() if not key.startswith("COMSOLQ_")}
    env["COMSOLQ_HOME"] = str(home)

    def command(*args):
        return subprocess.check_output([folder / "comsolq.exe", *args], env=env, timeout=10, stderr=subprocess.STDOUT)

    def read_folder():
        reply = json.loads(command("files", "J1", "--json"))
        if reply["folder"] != "J1" or not reply["files"]:
            raise RuntimeError("Expected files in J1.")

    def sample(*, restart):
        print("Restart" if restart else "First start")
        with subprocess.Popen([folder / "comsolq-engine.exe"], env=env) as engine:
            try:
                wait_for_engine(engine, command)
                idle(engine)
                if restart:
                    read_folder()
                    median, longest = check.timed(read_folder, 15)
                    print(f"15 warm files J1 --json commands: median {median:.2f} ms, longest {longest:.2f} ms")
                command("engine", "stop")
                if engine.wait(timeout=10) != 0:
                    raise RuntimeError("The engine did not exit cleanly.")
            finally:
                if engine.poll() is None:
                    engine.kill()

    sample(restart=False)
    backup = any(path.is_file() for path in Path(home).glob("backup/runner-????-??-??.db"))
    print("Daily backup before restart:", "present" if backup else "absent")
    sample(restart=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    parser.add_argument("--bin-dir", type=Path, default=target / "debug",
                        help="folder with comsolq and comsolq-engine (default: Cargo's debug folder)")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("The idle CPU measurement needs Windows.")
    for name in ("comsolq.exe", "comsolq-engine.exe"):
        if not (args.bin_dir / name).is_file():
            parser.error(f"Missing {args.bin_dir / name}. Build both programs first.")
    from builder.direct import standalone
    with standalone("measure-engine"), tempfile.TemporaryDirectory(prefix="comsolq-") as home:
        with closing(check.connect(Path(home) / "runner.db", "OFF")) as db:
            check.fill(db)
            jobs, files = db.execute("SELECT (SELECT count(*) FROM job), (SELECT count(*) FROM file)").fetchone()
            print(f"Sample: {jobs:,} jobs, {files:,} files")
        try:
            measure(args.bin_dir.resolve(), home)
        except subprocess.CalledProcessError as error:
            log = Path(home) / "engine.log"
            if log.is_file():
                print(log.read_text(encoding="utf-8"), file=sys.stderr)
            sys.exit(error.output.decode("utf-8", errors="replace").strip() or str(error))


if __name__ == "__main__":
    main()
