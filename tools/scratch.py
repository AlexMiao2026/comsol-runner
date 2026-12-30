"""Standalone test directory policy. Source: 0_devControl/test_support/scratch.py."""

import os
from pathlib import Path
import re
import stat
import sys
import tempfile


APFS = Path("/Volumes/APFS")
WINDOWS_DRIVE = Path("D:/")
# Python 3.12.4+ turns 0o700 into an owner and administrator ACL on Windows. Created
# from an elevated shell, that locks the user's normal processes out of the checkout.
DIRECTORY_MODE = 0o777 if os.name == "nt" else 0o700


def physical_directory(path):
    if not path.is_absolute() or ".." in path.parts:
        raise OSError(f"Expected an absolute local path: {path}")
    # Check each ancestor before creating children. Never create a missing volume.
    current = Path(path.anchor)
    for part in path.parts[1:]:
        current /= part
        try:
            info = current.lstat()
        except FileNotFoundError:
            if current == APFS:
                raise
            current.mkdir(mode=DIRECTORY_MODE, exist_ok=True)
            info = current.lstat()
        redirected = getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
        if redirected or not stat.S_ISDIR(info.st_mode):
            raise OSError(f"Redirected test directory: {current}")
    return path


def scratch(project, prefix, *, create=None, category="testing"):
    """Only allocation can fall back. Never repeat a test or its cleanup."""
    if (category not in ("testing", "worktrees") or not re.fullmatch(r"[\w-]+", project)
            or not re.fullmatch(r"[\w .-]+", prefix)):
        raise ValueError("Invalid scratch name")
    if create is None:
        create = tempfile.TemporaryDirectory
    if sys.platform not in ("darwin", "win32"):
        return create(dir=Path(tempfile.gettempdir()).resolve(), prefix=prefix)
    relative = Path("0_tmp") / category / project
    mac = sys.platform == "darwin"
    try:
        if mac:
            if APFS.is_symlink() or not os.path.ismount(APFS):
                raise OSError(f"{APFS} is not mounted")
            parent = APFS
        else:
            if not WINDOWS_DRIVE.is_dir():
                raise OSError(f"{WINDOWS_DRIVE} is unavailable")
            parent = WINDOWS_DRIVE / "Code"
        return create(dir=physical_directory(parent / relative), prefix=prefix)
    except OSError as error:
        fallback = (Path.home() / "Code" if mac
                    else Path(os.environ.get("LOCALAPPDATA", "")))
        if not fallback.is_absolute():
            raise OSError("An absolute LOCALAPPDATA path is required") from error
        print(f"Cannot allocate scratch ({error}). Trying {fallback / relative}", file=sys.stderr)
        return create(dir=physical_directory(fallback / relative), prefix=prefix)
