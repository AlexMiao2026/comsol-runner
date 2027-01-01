"""Stream both child pipes without putting tool text into JSON summaries."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
import re
import subprocess
import sys
from threading import Lock

from run_history import mirror_directory
from scratch import physical_directory


def open_log(run_id):
    directory = physical_directory(mirror_directory() / "comsolrunner-diagnostics")
    info = directory.stat()
    if os.name == "posix" and (info.st_uid != os.getuid() or info.st_mode & 0o077):
        raise PermissionError("Expected a private diagnostics directory.")
    path = directory / (run_id + ".log")
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    return os.fdopen(fd, "w", encoding="utf-8", newline="")


CASE = re.compile(r"test (.+?) \.\.\. (ok|FAILED|ignored(?:, .*)?)$")
OUTCOMES = {"ok": "passed", "FAILED": "failed", "ignored": "ignored"}


class Results:
    def __init__(self):
        self.counts = {}
        # A single Cargo process can report multiple targets.
        self.cases = []
        self.listed = []
        self.malformed_listing = []

    def line(self, text):
        if text.rstrip().endswith(": test"):
            self.listed.append(text.rstrip().removesuffix(": test"))
        elif re.match(r"^(?:\w+::)+replay_", text) and not text.rstrip().endswith(": bench"):
            self.malformed_listing.append(text.strip())
        elif case := CASE.match(text):
            self.cases.append((case[1], case[2].partition(",")[0]))
        elif summary := re.match(r"Ran (\d+) tests? in ", text):
            self.counts = {"tests": int(summary[1]), "skipped": 0, "failed": 0}
        elif self.counts and re.match(r"(?:OK|FAILED) \(", text):
            parts = dict(re.findall(r"(failures|errors|skipped|unexpected successes)=(\d+)", text))
            self.counts["skipped"] = int(parts.pop("skipped", 0))
            self.counts["failed"] = sum(map(int, parts.values()))
        elif summary := re.match(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored", text):
            passed, failed, ignored = map(int, summary.groups())
            for key, value in (("tests", passed + failed + ignored), ("failed", failed), ("skipped", ignored)):
                self.counts[key] = self.counts.get(key, 0) + value

    def required_cases(self, names, *, exact=False):
        expected = set(names)
        observed = Counter(name for name, _ in self.cases)
        passed = {name for name, outcome in self.cases if outcome == "ok"}
        problems = [f"Expected one pass for {name}" for name in sorted(expected)
                    if name not in passed or observed[name] != 1]
        if exact:
            problems.extend(f"Unexpected case {name}" for name in sorted(observed.keys() - expected))
        return problems

    def evidence(self, filters):
        """Passed, failed and ignored cases for each filter. Ignored cases never count as passes."""
        found = {}
        for name in filters:
            counts = dict.fromkeys(OUTCOMES.values(), 0)
            for case, outcome in self.cases:
                if name in case:
                    counts[OUTCOMES[outcome]] += 1
            found[name] = counts
        return found


def relay(command, cwd, env, log):
    # Windows anonymous pipes need independent readers. Each sink receives the same tagged text.
    results = Results()
    lock = Lock()

    def drain(channel, pipe):
        try:
            for line in pipe:
                with lock:
                    results.line(line)
                    tagged = f"[{channel}] " + line.removesuffix("\n")
                    for stream in (log, sys.stderr):
                        print(tagged, file=stream, flush=True)
        except BaseException:
            child.kill()
            raise

    with subprocess.Popen(command, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, encoding="utf-8", errors="replace") as child, ThreadPoolExecutor(2) as readers:
        futures = [readers.submit(drain, channel, getattr(child, channel)) for channel in ("stdout", "stderr")]
        try:
            code = child.wait()
            for future in futures:
                future.result()
        except BaseException:
            child.kill()
            raise
    results.counts["signal" if code < 0 else "exitCode"] = abs(code)
    return code, results
