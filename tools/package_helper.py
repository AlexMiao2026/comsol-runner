"""Pack a trusted native Mac build. The coordinator embeds this file for first-time setup.

    python3 tools/package_helper.py lab.cqh

Use a new output file. Copy the package and its .sha256 file by a trusted route to
the queue owner's .comsol-runner/helpers folder, named after the SSH alias.
"""

import argparse
import hashlib
import json
import os
import platform
import plistlib
import re
import stat
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

APP = "COMSOL runner.app"
FILES = (
    "comsolq",
    "comsolq-engine",
    APP + "/Contents/MacOS/COMSOLRunner",
    APP + "/Contents/MacOS/comsolq-engine",
    APP + "/Contents/Info.plist",
    APP + "/Contents/Resources/icon.icns",
    APP + "/Contents/_CodeSignature/CodeResources",
)
MAX_BYTES = 256 * 1024 * 1024
CPU = {"arm64": 0x0100000C, "x86_64": 0x01000007}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def checked_file(path):
    path = path.absolute()
    require(path.resolve(strict=True) == path and not any(p.is_symlink() for p in path.parents),
            "Use build files without links.")
    info = path.lstat()
    # Cargo can hard-link a build output to its own cache. Only the bytes go into the package.
    require(stat.S_ISREG(info.st_mode) and 0 < info.st_size <= MAX_BYTES, "Expected a regular build file.")
    if os.name == "posix":
        require(info.st_uid == os.getuid(), "Use build files you own.")
    return info.st_size


def copy_exact(source, size, destination=None):
    digest = hashlib.sha256()
    while size:
        block = source.read(min(size, 65536))
        require(block, "Incomplete package.")
        digest.update(block)
        if destination is not None:
            destination.write(block)
        size -= len(block)
    return digest.hexdigest()


def verify(paths, arch, version):
    require(arch in CPU and platform.machine() == arch, "Build for this Mac's architecture.")
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "Invalid runner version.")
    for path in paths[:4]:
        with path.open("rb") as program:
            header = program.read(16)
        require(len(header) == 16 and struct.unpack("<II4xI", header) == (0xFEEDFACF, CPU[arch], 2),
                "Expected a native Mac executable.")
    app = paths[2].parents[2]
    with paths[4].open("rb") as plist:
        info = plistlib.load(plist)
    require(info.get("CFBundleExecutable") == "COMSOLRunner" and info.get("CFBundleShortVersionString") == version,
            "The app version is different.")
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", app], check=True, timeout=20)
    for path in [paths[0], paths[1], paths[3]]:
        actual = subprocess.check_output([path, "--version"], stdin=subprocess.DEVNULL, timeout=5)
        require(actual == (version + "\n").encode("ascii"), "Build all the programs at the same version.")


def pack(programs, app, output):
    paths = [programs / name for name in FILES[:2]] + [app / Path(name).relative_to(APP) for name in FILES[2:]]
    sizes = [checked_file(path) for path in paths]
    require(sum(sizes) <= MAX_BYTES, "The package is too large.")
    with paths[4].open("rb") as plist:
        version = plistlib.load(plist)["CFBundleShortVersionString"]
    arch = platform.machine()
    verify(paths, arch, version)
    entries = []
    for path, size in zip(paths, sizes):
        with path.open("rb") as source:
            entries.append([size, copy_exact(source, size)])
    # No archive paths, links, permissions or scripts come from the package.
    manifest = dict(format=1, version=version, arch=arch, files=entries)
    header = json.dumps(manifest, separators=(",", ":")).encode("ascii") + b"\n"
    require(len(header) <= 2048 and sum(sizes) + len(header) <= MAX_BYTES, "The package is too large.")
    with output.open("xb") as target:
        target.write(header)
        for path, (size, expected) in zip(paths, entries):
            with path.open("rb") as source:
                require(copy_exact(source, size, target) == expected and not source.read(1), "A build file changed.")
    with output.open("rb") as source:
        digest = copy_exact(source, output.stat().st_size)
    with Path(str(output) + ".sha256").open("x", encoding="ascii") as checksum:
        checksum.write(digest + "\n")
    return digest


def unpack(source, stage, version):
    header = source.readline(2049)
    require(len(header) <= 2048 and header.endswith(b"\n"), "Invalid package header.")
    meta = json.loads(header)
    require(set(meta) == {"format", "arch", "version", "files"} and meta["format"] == 1
            and meta["version"] == version and meta["arch"] in CPU and meta["arch"] == platform.machine(),
            "Build for this Mac and this runner version.")
    require(len(meta["files"]) == len(FILES), "Incomplete file list.")
    total = len(header)
    paths = []
    for index, (name, (size, digest)) in enumerate(zip(FILES, meta["files"])):
        require(type(size) is int and 0 < size <= MAX_BYTES - total, "Invalid package size.")
        total += size
        path = stage / name
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with path.open("xb") as dest:
            require(copy_exact(source, size, dest) == digest, "Damaged package.")
        path.chmod(0o700 if index < 4 else 0o600)
        paths.append(path)
    require(not source.read(1), "Unexpected data after package.")
    verify(paths, meta["arch"], version)


def private_home(home):
    require(home.is_absolute() and home.resolve(strict=True) == home and home.stat().st_uid == os.getuid()
            and not home.stat().st_mode & 0o022, "Use a private home folder without links.")


def empty_destination(home):
    private_home(home)
    for name in [".comsol-runner", "comsol-jobs"]:
        require(not os.path.lexists(home / name), "This computer has runner files already.")


def receive(version):
    if sys.platform != "darwin" or any(k.startswith("COMSOLQ_") for k in os.environ):
        return 40
    home = Path.home()
    try:
        empty_destination(home)
    except (OSError, ValueError):
        return 41
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=home, prefix=".comsolq-") as folder:
        stage = Path(folder)
        try:
            unpack(sys.stdin.buffer, stage, version)
        except (OSError, TypeError, KeyError, ValueError, subprocess.SubprocessError):
            return 42
        try:
            empty_destination(home)
            subprocess.run([stage / "comsolq", "engine", "install", "--helper", "--window", stage / APP],
                           cwd=stage, check=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, timeout=60)
        except (OSError, ValueError, subprocess.SubprocessError):
            return 43
    print("helper-ready")
    return 0


if __name__ == "__main__":
    if sys.argv[:2] == ["-c", "receive"] and len(sys.argv) == 3:
        sys.exit(receive(sys.argv[2]))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--bin", type=Path, default=Path("target/release"))
    parser.add_argument("--app", type=Path, default=Path("frontend/mac/.generated") / APP)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Build and package the Mac helper on a Mac.")
    from builder.direct import standalone
    with standalone("package-helper", kind="build"):
        print(pack(args.bin, args.app, args.output))
