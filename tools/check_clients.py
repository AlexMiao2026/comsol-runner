"""Private programs and a restricted environment for check_jobs.py and check_bridge.py.

Each case brings its own scratch folder, homes, projects and cleanup. No case shares them.
"""

import os
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEBUG = ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "debug"
EXE = ".exe" if os.name == "nt" else ""


def private_programs(root):
    """Copy the CLI, the engine and replay into root. Return the three copies in this order."""
    cli, engine, replay = f"comsolq{EXE}", f"comsolq-engine{EXE}", f"replay{EXE}"
    # A caller copies before it starts anything, so a missing program stops the case here.
    return [Path(shutil.copy(source, root)) for source in (DEBUG / cli, DEBUG / engine, DEBUG / "examples" / replay)]


def private_env(root, home, replay):
    # Do not pass the caller's session, credentials, settings or home to the engine or its children.
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR") if k in os.environ}
    env.update(HOME=str(root), USERPROFILE=str(root), TMP=str(root), TEMP=str(root), TMPDIR=str(root),
               COMSOLQ_HOME=str(home), COMSOLQ_REPLAY=str(replay))
    return env
