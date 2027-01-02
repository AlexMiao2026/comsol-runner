"""Static rules, private test homes and the full host regression."""

import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse
from pathlib import Path

from scratch import scratch

ROOT = Path(__file__).resolve().parents[2]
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
REACHES = {
    ".rs": r"\b(?:crate|super|comsolq_pages|comsolq_shared)::(?:\{{[^;]*?\b)?{page}\b",
    ".ts": r"""["']\.\./{page}/""",
    ".tsx": r"""["']\.\./{page}/""",
    ".css": r"\.\./{page}/",
    ".swift": r"(?im)^\s*import\s+{page}\b",
    ".js": r"""\bpanel\.page\(["']{page}["']\)""",
}
# Clients cannot depend on the engine crate.
USES = {
    "comsolq-shared": set(),
    "comsolq-engine": {"comsolq-shared"},
    "comsolq-pages": {"comsolq-shared"},
    "comsolq": {"comsolq-shared", "comsolq-pages"},
    "comsol-runner-windows": {"comsolq-shared", "comsolq-pages"},
    "comsol-runner-mac": {"comsolq-shared", "comsolq-pages"},
}


def read(path):
    return (ROOT / path).read_text("utf-8")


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
                if not reach:
                    continue
                text = file.read_text("utf-8")
                for other in PAGES:
                    if other != page and re.search(reach.format(page=other), text):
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
            found.append(f"{package['name']} is new. Say in tools/builder/host.py and ARCHITECTURE.md what it may use.")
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


def test_env(directory):
    env = {key: value for key, value in os.environ.items() if not key.startswith("COMSOLQ_")}
    # Replay requires the home to be a strict descendant of the child process's temp directory.
    home = Path(directory) / "q"
    home.mkdir()
    env.update(COMSOLQ_HOME=str(home), TMPDIR=directory, TEMP=directory, TMP=directory)
    return env


# Edits to listed files defer replay. Host regression requires every listed replay case.
REPLAY_FILES = {
    "backend/engine/src/runs/worker/tests.rs": "runs::worker::tests::replay_",
    "backend/engine/src/runs/worker/remote/tests.rs": "runs::worker::remote::tests::replay_",
    "backend/engine/src/submission/tests.rs": "submission::tests::replay_",
    "backend/engine/src/gateway/tests.rs": "gateway::tests::replay_",
    "backend/engine/src/execution/remote_tests.rs": "execution::tests::remote_tests::replay_",
    "backend/engine/src/engine/sizing_tests.rs": "engine::sizing::tests::replay_",
    "backend/engine/src/shared/doors.rs": "shared::doors::replay_",
}
REPLAY_CASES = tuple(REPLAY_FILES.values())
REPLAY_TARGETS = ("cargo", "test", "-p", "comsolq-engine", "--lib", "--bin", "comsolq-engine")
LIVE_CASE = "commands_and_the_live_window_share_one_queue"
CONTRACT_CASE = "the_page_knows_the_types_of_the_backend"


def replay_program():
    """The replay program in the build output, or why it cannot be used. Call only after the replay build passed."""
    program = DEBUG / "examples" / f"replay{EXE}"
    if not program.is_file() or not os.access(program, os.X_OK):
        return None, [f"{program} is missing or cannot run. Build it with cargo build -p comsolq-engine --example replay."]
    return program.resolve(strict=True), []


def worker_cases():
    if WINDOWS:
        return (
            "runs::windows::tests::measurement_has_a_hard_cap_and_ends_on_last_close",
            "runs::windows::tests::job_limits_and_freeze_cover_descendants_after_restart",
            "runs::windows::tests::reopen_only_the_live_run_and_end_only_its_job",
            *("runs::worker::tests::windows_startup::" + case for case in (
                "empty_journal", "partial_journal", "mismatched_identity",
                "a_missing_job_does_not_prove_the_worker_exited", "failed_stop_keeps_the_same_process_alive",
                "completed_during_restart")),
        )
    cases = ["runs::unix::a_detached_worker_is_reaped_without_waiting_for_other_children"]
    if MAC:
        cases.append("runs::unix::mac::group_permission_error_requires_a_single_exiting_leader")
    return cases


def replay_listed(results, expected):
    problems = [f"Invalid replay listing: {line}" for line in results.malformed_listing]
    for name in results.listed:
        if "replay_" not in name:
            continue
        if not name.startswith(REPLAY_CASES):
            problems.append(f"The ignored case {name} matches no prefix in REPLAY_FILES.")
        elif name in expected:
            problems.append(f"Duplicate replay case {name}.")
        else:
            expected.add(name)
    for prefix in REPLAY_CASES:
        if not any(name.startswith(prefix) for name in expected):
            problems.append(f"No ignored replay case listed for {prefix}.")
    return problems


def replay_tests(history):
    # Run only replay cases. They require an isolated home and a validated replay program.
    what = "Rust: worker, sizing and submission with replay"
    program, problems = replay_program()
    if problems:
        history.inspect("replay-tests", what, lambda: problems)
        return
    with scratch("comsol-runner", "cq-") as directory:
        env = test_env(directory)
        env["COMSOLQ_REPLAY"] = str(program)
        expected = set()
        if not history.run("replay-list", "list the ignored replay cases", *REPLAY_TARGETS, "--", "--ignored",
                           "--list", env=env, validate=lambda results: replay_listed(results, expected)):
            blocked(history, "replay-tests")
            return
        history.run("replay-tests", what, *REPLAY_TARGETS, "--", "--ignored", *REPLAY_CASES,
                    env=env, filters=REPLAY_CASES, required=sorted(expected), exact=True)


def live_pages(history):
    what = "Rust: live pages and commands with replay"
    program, problems = replay_program()
    if problems:
        history.inspect("live-pages", what, lambda: problems)
        return
    with scratch("comsol-runner", "cq-") as directory:
        env = test_env(directory)
        env["COMSOLQ_TEST_BIN_DIR"] = str(DEBUG.resolve(strict=True))
        env["COMSOLQ_REPLAY"] = str(program)
        history.run("live-pages", what, "cargo", "test", "-p", "comsolq-pages", "--test", "live",
                    "--", "--ignored", LIVE_CASE, env=env, filters=[LIVE_CASE])


def blocked(history, *names):
    """Steps that cannot run because a build they need failed. The failed build already fails the run."""
    history.steps.extend({"name": name, "status": "blocked"} for name in names)
    history.update(steps=history.steps)


def python_cases(results):
    counts = results.counts
    if counts.get("tests", 0) <= counts.get("skipped", 0) + counts.get("failed", 0):
        return ["No Python test passed. Check the script and its selection."]
    return []


def workflow(run):
    run("workflow", "selection and focused checks", sys.executable, "-B", "tools/builder/test_plan.py", validate=python_cases)
    run("workflow-execution", "grouped Cargo checks and their evidence", sys.executable, "-B",
        "tools/builder/test_execution.py", validate=python_cases)


PYTHON_SUITES = {
    "python-sdk": "sdk/python/tests",
    "python-example": "examples/async_optimization",
}


def python_tests(run, name):
    with scratch("comsol-runner", "python-") as directory:
        run(name, name, sys.executable, "-B", "-m", "unittest", "discover", "-s", PYTHON_SUITES[name],
            env=test_env(directory), validate=python_cases)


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


def project(history, rules_only):
    history.inspect("pages", "Queen, Jobs, Projects, Files and Settings keep their code separate", pages_apart)
    history.inspect("crates", "nobody but the engine uses the engine", crates)
    history.inspect("colours", "the design and both windows have the same colours", colours)
    history.inspect("links", "the documents' links", links)
    if shutil.which("node"):
        history.inspect("example", "the example is that of the design", example)
    else:
        history.steps.append({"name": "example", "status": "skipped"})
        history.update(steps=history.steps)
    if rules_only:
        return

    run = history.run
    run("package-helper", "Mac helper package", sys.executable, "-B", "tools/test_package_helper.py")
    run("scenarios", "scenario timing, solver tolerances and SSH routes", sys.executable, "-B", "tools/test_scenarios.py", validate=python_cases)
    for name in PYTHON_SUITES:
        python_tests(run, name)
    workflow(run)
    run("history", "check history", sys.executable, "-B", "tools/test_check_history.py", validate=python_cases)
    if WINDOWS:
        if not (ROOT / "frontend/windows/node_modules").exists():
            raise RuntimeError("First `npm ci` in frontend/windows.")
        # Compare the generated contract before its consumer. vite:build checks TypeScript once.
        with scratch("comsol-runner", "cq-") as directory:
            passed = run("windows-rust", "window for Windows: Rust and generated contract", "cargo", "test", "--locked",
                         "-p", "comsol-runner-windows", env=test_env(directory), required=[CONTRACT_CASE])
        if passed:
            run("vite", "window for Windows: page", "npm", "run", "vite:build", cwd="frontend/windows", kind="build")
        else:
            blocked(history, "vite")
    run("format", "Rust: format", "cargo", "fmt", "--all", "--check")
    # The Tauri app targets Windows only.
    lint = ["--workspace"] if WINDOWS else ["--workspace", "--exclude", "comsol-runner-windows"]
    run("clippy", "Rust: lints", "cargo", "clippy", *lint, "--all-targets", "--", "-D", "warnings")
    # Windows tests already ran before the page build.
    with scratch("comsol-runner", "cq-") as directory:
        run("rust", "Rust: tests", "cargo", "test", "--workspace", "--exclude", "comsol-runner-windows",
            env=test_env(directory), required=worker_cases())
    replay = run("replay", "Rust: replay", "cargo", "build", "-p", "comsolq-engine", "--example", "replay", kind="build")
    if replay:
        replay_tests(history)
    else:
        blocked(history, "replay-tests")
    if run("programs", "Rust: programs", "cargo", "build", kind="build"):
        history.inspect("command", "the engine by command", by_command, show_time=True)
        if replay:
            live_pages(history)
            run("jobs", "jobs by command with replay", sys.executable, "tools/check_jobs.py", validate=python_cases)
            run("bridge", "queue and helper by command with replay", sys.executable, "tools/check_bridge.py", validate=python_cases)
        else:
            blocked(history, "live-pages", "jobs", "bridge")
    else:
        blocked(history, "command", "live-pages", "jobs", "bridge")
    run("database", "the database with 12,000 jobs", sys.executable, "backend/engine/database/check.py")
    if MAC:
        run("mac", "window for the Mac", "zsh", "frontend/mac/build.sh", kind="build")
