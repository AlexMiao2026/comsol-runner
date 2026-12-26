"""Measure a Builder Dist window with its own paused queue. Run on a quiet desktop."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).parent
sys.path.insert(0, str(ROOT))
from backend.engine.database import check

WINDOWS = sys.platform == "win32"


def prepare(home):
    with closing(check.connect(home / "runner.db", "OFF")) as db:
        check.fill(db)
        db.execute("UPDATE submission SET folder=?||'/J'||id", (home.as_posix(),))
        # The shared SQL fixture names Windows as the local machine.
        if not WINDOWS:
            db.execute("UPDATE machine SET address='win' WHERE id='win'")
            db.execute("UPDATE machine SET address=NULL WHERE id='mac'")
        db.execute("UPDATE machine SET removed_at=? WHERE address IS NOT NULL", (check.NOW,))
        db.execute("INSERT INTO setting VALUES('queue_paused_by','owner')")
        if db.execute("SELECT count(*) FROM job_input").fetchone()[0]:
            raise RuntimeError("The fixture must have no solver inputs.")
        print("Jobs, files:", db.execute("SELECT (SELECT count(*) FROM job), (SELECT count(*) FROM file)").fetchone(), flush=True)


def measure(app, seconds, home):
    folder = app.parent if WINDOWS else app / "Contents/MacOS"
    suffix = ".exe" if WINDOWS else ""
    ui = app if WINDOWS else folder / "COMSOLRunner"
    cli, engine = (folder / (name + suffix) for name in ("comsolq", "comsolq-engine"))
    for p in [ui, cli, engine]:
        if not p.is_file():
            raise FileNotFoundError(p)
    env = {k: v for k, v in os.environ.items() if not k.startswith("COMSOLQ_")}
    env["COMSOLQ_HOME"] = str(home)
    if WINDOWS:
        env["WEBVIEW2_USER_DATA_FOLDER"] = str(home / "webview")
        probe = [shutil.which("pwsh") or "powershell.exe", "-NoProfile", "-File", str(HERE / "sample.ps1")]
    else:
        probe = [str(home / "measure")]
        sp.run(["xcrun", "clang", "-O2", "-fobjc-arc", "-framework", "AppKit", "-framework", "IOKit",
                str(HERE / "sample.m"), "-o", *probe], check=True)
    prepare(home)

    def command(*args):
        return sp.check_output([cli, *args], env=env, timeout=20, stderr=sp.STDOUT)

    with sp.Popen([engine], env=env) as service:
        try:
            # A blocking wait keeps startup and the first backup out of the timed interval.
            try:
                service.wait(timeout=5)
                raise RuntimeError((home / "engine.log").read_text(encoding="utf-8"))
            except sp.TimeoutExpired:
                pass
            if not json.loads(command("files", "J1", "--json"))["files"]:
                raise RuntimeError("The test queue is missing its sample files.")
            with sp.Popen([ui], env=env) as window:
                try:
                    sp.run([*probe, str(window.pid), str(service.pid), str(seconds)], check=True, timeout=4 * seconds + 60)
                finally:
                    if window.poll() is None:
                        window.terminate()
                    window.wait(timeout=12)
            command("engine", "stop")
            if service.wait(timeout=12) != 0:
                raise RuntimeError("Test engine stopped unexpectedly.")
        finally:
            if service.poll() is None:
                service.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="Path to the Dist .exe or .app")
    parser.add_argument("--seconds", type=int, default=20, help="Seconds in each state")
    args = parser.parse_args()
    if args.seconds < 5 or sys.platform not in ("win32", "darwin"):
        parser.error("Run on Windows or macOS with at least five seconds per state.")
    app = args.app.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="cq-b-") as temp:
        measure(app, args.seconds, Path(temp).resolve())


if __name__ == "__main__":
    main()
