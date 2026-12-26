"""Checks the whole project: `py -3 tools/check.py`, on a Mac `python3 tools/check.py`. One to two minutes.

First the rules of ARCHITECTURE.md that no compiler knows, then the builds and tests of everything that can be
built on this system. `--rules` stops after the rules, which take a second.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.parse
from pathlib import Path

from scratch import scratch

ROOT = Path(__file__).resolve().parent.parent
WINDOWS, MAC = os.name == "nt", sys.platform == "darwin"
DEBUG = ROOT / os.environ.get("CARGO_TARGET_DIR", "target") / "debug"
EXE = ".exe" if WINDOWS else ""

# Queen and Jobs use the same queue commands and engine operations.
DOMAINS = ("queue", "files", "settings")
PAGES = ("queue", "jobs", "projects", "files", "settings")
BLOCKS = {
    "backend/engine/src": DOMAINS,
    "backend/cli/src": DOMAINS,
    "backend/pages/src": PAGES,
    "frontend/windows/src": PAGES,
    "frontend/mac": PAGES,
    "design": PAGES,
}
# How a file reaches into the folder of another page, by its ending.
REACHES = {
    ".rs": r"\b(?:crate|super|comsolq_pages|comsolq_shared)::(?:\{{[^;]*?\b)?{page}\b",
    ".ts": r"""["']\.\./{page}/""",
    ".tsx": r"""["']\.\./{page}/""",
    ".css": r"\.\./{page}/",
    ".swift": r"(?im)^\s*import\s+{page}\b",
    ".js": r"""\bpanel\.page\(["']{page}["']\)""",
}
# Which of our crates each of them may use. No front end and no command ever touches the engine itself.
USES = {
    "comsolq-shared": set(),
    "comsolq-engine": {"comsolq-shared"},
    "comsolq-pages": {"comsolq-shared"},
    "comsolq": {"comsolq-shared", "comsolq-pages"},
    "comsol-runner-windows": {"comsolq-shared", "comsolq-pages"},
    "comsol-runner-mac": {"comsolq-shared", "comsolq-pages"},
}

wrong = []


def say(what, problems, seconds=None):
    wrong.extend(problems)
    print(("WRONG " if problems else "ok    ") + what + (f"  ({seconds:.0f} s)" if seconds else ""), flush=True)
    for problem in problems:
        print("      " + problem.replace("\n", "\n      "))


def read(path):
    return (ROOT / path).read_text("utf-8")


# ---------------------------------------------------------------- rules


def pages_apart():
    found = []
    for block, required in BLOCKS.items():
        folders = {folder.name.lower(): folder for folder in (ROOT / block).iterdir() if folder.is_dir()}
        for page in required:
            if page not in folders:
                found.append(f"{block} has no folder {page}")
                continue
            for file in sorted(folders[page].rglob("*")):
                reach = REACHES.get(file.suffix)
                for other in PAGES:
                    if reach and other != page and re.search(reach.format(page=other), file.read_text("utf-8")):
                        found.append(f"{file.relative_to(ROOT).as_posix()} uses the page {other}. Shared things belong into shared.")
    return found


def crates():
    done = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if done.returncode:
        return [done.stderr.strip()]
    found = []
    for package in json.loads(done.stdout)["packages"]:
        ours = {d["name"] for d in package["dependencies"] if d.get("path")}
        if package["name"] not in USES:
            found.append(f"{package['name']} is new. Say in tools/check.py and ARCHITECTURE.md what it may use.")
        elif ours - USES[package["name"]]:
            found.append(f"{package['name']} may not use {', '.join(sorted(ours - USES[package['name']]))}")
    return found


def colours():
    from design_tokens import stale
    def named(path):
        root = re.search(r":root \{(.*?)\n\}", read(path), re.S)[1]
        return dict(re.findall(r"--([\w-]+): #([0-9a-f]{6});", root))

    def hues(path, name):
        return re.findall(rf"(?m)^\.{name}-\w+ \{{ --hue: #([0-9a-f]{{6}}); \}}", read(path))

    palette = read("frontend/mac/Shared/Tokens.swift")
    swift = {re.sub("([A-Z])", r"-\1", name).lower(): value for name, value in re.findall(r"let (\w+) = Color\(hex: 0x([0-9a-f]{6})\)", palette)}
    swift_hues = re.findall(r"0x([0-9a-f]{6})", re.search(r"let hues = \[(.*?)\]", palette)[1])
    design, design_hues = named("design/shared/look.css"), hues("design/shared/look.css", "hue")
    found = stale()
    for what, theirs in (("Windows", named("frontend/windows/src/shared/tokens.css")), ("the Mac", swift)):
        for name in sorted(design.keys() | theirs.keys()):
            if design.get(name) != theirs.get(name):
                found.append(f"{name} is {design.get(name)} in the design and {theirs.get(name)} on {what}")
    lists = {
        "projects on Windows": hues("frontend/windows/src/shared/tokens.css", "hue"),
        "projects on the Mac": swift_hues,
        "kinds of files in the design, with the last": hues("design/files/files.css", "kind") + design_hues[-1:],
        "kinds of files on Windows, with the last": hues("frontend/windows/src/files/files.css", "kind") + design_hues[-1:],
    }
    return found + [f"the hues for {what} are not those of the design" for what, list_ in lists.items() if list_ != design_hues]


def links():
    """Relative links in the documents, with their headings."""

    def anchors(file):
        text = re.sub(r"(?ms)^```.*?^```", "", file.read_text("utf-8"))
        heads = (re.sub(r"`|\*|\[([^\]]*)\]\([^)]*\)", lambda m: m[1] or "", head) for head in re.findall(r"(?m)^#+ (.+)$", text))
        return {re.sub(r"[^\w\- ]", "", head.strip().lower()).replace(" ", "-") for head in heads}

    listed = subprocess.run(["git", "ls-files", "--cached", "--others", "--exclude-standard", "*.md"], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if listed.returncode:
        return [listed.stderr.strip()]
    found = []
    for name in sorted(set(listed.stdout.split("\n")) - {""}):
        file = ROOT / name
        if not file.exists():
            continue
        text = re.sub(r"(?ms)^```.*?^```", "", file.read_text("utf-8"))
        for link in re.findall(r"\]\(([^)\s]+)\)", text):
            path, _, anchor = link.partition("#")
            target = (file.parent / urllib.parse.unquote(path)).resolve() if path else file
            if re.match(r"https?:|mailto:", link):
                continue
            if not target.exists() or anchor and target.suffix == ".md" and anchor not in anchors(target):
                found.append(f"{name}: {link} leads nowhere")
    return found


def example():
    """The example of the windows is one moment of the simulated engine in the design."""
    with scratch("comsol-runner", "example-") as folder:
        new = Path(folder) / "afternoon.json"
        done = subprocess.run(["node", "design/export-example.mjs", str(new)], cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
        if done.returncode:
            return [done.stderr.strip()]
        if json.loads(new.read_text("utf-8")) != json.loads(read("backend/pages/example/afternoon.json")):
            return ["backend/pages/example/afternoon.json is old: node design/export-example.mjs"]
    return []


# ---------------------------------------------------------------- builds and tests


def run(what, *command, cwd=".", env=None, show_output=False):
    begin = time.time()
    done = subprocess.run([shutil.which(command[0]) or command[0], *command[1:]], cwd=ROOT / cwd, env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
    say(what, [f"{' '.join(command)}\n" + "\n".join(done.stdout.strip().split("\n")[-40:])] if done.returncode else [], time.time() - begin)
    if show_output and done.returncode == 0:
        print(done.stdout.rstrip())
    return done.returncode == 0


def test_env(directory):
    env = {key: value for key, value in os.environ.items() if not key.startswith("COMSOLQ_")}
    # Replay requires the home to be a strict descendant of the child process's temp directory.
    home = Path(directory) / "q"
    home.mkdir()
    env.update(COMSOLQ_HOME=str(home), TMPDIR=directory, TEMP=directory, TMP=directory)
    return env


def replay_tests():
    # The replay_* tests return early in a normal cargo test so they never launch COMSOL.
    with scratch("comsol-runner", "cq-") as directory:
        env = test_env(directory)
        env["COMSOLQ_REPLAY"] = str((DEBUG / "examples" / f"replay{EXE}").resolve(strict=True))
        run("Rust: worker, sizing and submission with replay", "cargo", "test", "-p", "comsolq-engine",
            "--lib", "--bin", "comsolq-engine", "--", "::replay_", env=env)


def live_pages():
    with scratch("comsol-runner", "cq-") as directory:
        env = test_env(directory)
        env["COMSOLQ_TEST_BIN_DIR"] = str(DEBUG.resolve(strict=True))
        env["COMSOLQ_REPLAY"] = str((DEBUG / "examples" / f"replay{EXE}").resolve(strict=True))
        run("Rust: live pages and commands with replay", "cargo", "test", "-p", "comsolq-pages",
            "--test", "live", "--", "--ignored", env=env)


def by_command():
    """The engine, started, used and ended by command, in a folder of its own."""
    found = []
    comsolq = DEBUG / f"comsolq{EXE}"
    with scratch("comsol-runner", "cq-") as directory:
        env = test_env(directory)

        def ask(code, *words):
            try:
                done = subprocess.run([str(comsolq), *words], env=env, capture_output=True, text=True, encoding="utf-8", timeout=20)
            except subprocess.TimeoutExpired:
                # Whoever reads the answer waits for as long as the engine holds the same pipe.
                found.append(f"comsolq {' '.join(words)} did not come back")
                return ""
            if done.returncode != code:
                found.append(f"comsolq {' '.join(words)} ended with {done.returncode} instead of {code}: {(done.stdout + done.stderr).strip()}")
            return done.stdout

        ask(5, "list")
        ask(0, "engine", "start")
        try:
            ask(0, "pause")
            number = re.search(r"undo (\d+)", ask(0, "resume"))
            ask(2, "machine", "--cores", "3")
            name = json.loads(ask(0, "machine", "--json") or '{"machines": [{"name": "?"}]}')["machines"][0]["name"]
            ask(0, "machine", name, "--cores", "3")
            if "3 of" not in ask(0, "machine", name):
                found.append("a new limit is not shown")
            ask(0, "undo", number[1] if number else "0")
            if "Paused" not in ask(0, "list"):
                found.append("undo did not pause the queue again")
        finally:
            # Stop waits up to 15 seconds for the engine to release its exclusive lock.
            ask(0, "engine", "stop")
        ask(5, "list")
        if "Stopped." not in ask(0, "engine", "log"):
            found.append("the engine did not record a clean stop")
    return found


def main():
    say("Queen, Jobs, Projects, Files and Settings keep their code separate", pages_apart())
    say("nobody but the engine uses the engine", crates())
    say("the design and both windows have the same colours", colours())
    say("the documents' links", links())
    if shutil.which("node"):
        say("the example is that of the design", example())
    if "--rules" in sys.argv:
        return

    run("Mac helper package", sys.executable, "-B", "tools/test_package_helper.py")
    run("scenario timing, solver tolerances and SSH routes", sys.executable, "-B", "tools/test_scenarios.py")
    if WINDOWS:
        if not (ROOT / "frontend/windows/node_modules").exists():
            sys.exit("First `npm ci` in frontend/windows.")
        run("window for Windows: page", "npm", "run", "vite:build", cwd="frontend/windows")
    # Tauri's libraries for the Mac are not used, so the window for Windows is left out there.
    here = ["--workspace"] if WINDOWS else ["--workspace", "--exclude", "comsol-runner-windows"]
    run("Rust: format", "cargo", "fmt", "--all", "--check")
    run("Rust: lints", "cargo", "clippy", *here, "--all-targets", "--", "-D", "warnings")
    with scratch("comsol-runner", "cq-") as directory:
        run("Rust: tests", "cargo", "test", *here, env=test_env(directory))
    replay = run("Rust: replay", "cargo", "build", "-p", "comsolq-engine", "--example", "replay")
    if replay:
        replay_tests()
    if run("Rust: programs", "cargo", "build"):
        begin = time.time()
        say("the engine by command", by_command(), time.time() - begin)
        if replay:
            live_pages()
            run("jobs by command with replay", sys.executable, "tools/check_jobs.py")
            run("queue and helper by command with replay", sys.executable, "tools/check_bridge.py")
    run("the database with 12,000 jobs", sys.executable, "backend/engine/database/check.py", show_output=True)
    if MAC:
        run("window for the Mac", "zsh", "frontend/mac/build.sh")


main()
print(f"\n{len(wrong)} wrong" if wrong else "\nall as it should be")
sys.exit(1 if wrong else 0)
