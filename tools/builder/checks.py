"""Step reporting for project and scenario checks."""

from contextlib import contextmanager
import shutil
import subprocess
import time

from builder.diagnostics import open_log, relay
from run_history import Run, _outcome


class Checks(Run):
    """Track the fixed phases of a project or scenario run, independently of its console output."""

    def __init__(self, root, **metadata):
        super().__init__(root, "comsolrunner", **metadata)
        self.steps = []
        self.wrong = 0
        self.returncode = 0
        self.log = None
        # Filter evidence by step index. The v1 history schema has no field for it.
        self.details = {}

    def diagnostics(self):
        if self.log is None:
            self.log = open_log(self.run_id)
            self.update(diagnosticRef=self.run_id + ".log")
        return self.log

    def __exit__(self, exc_type, exc, traceback):
        try:
            if isinstance(exc, subprocess.CalledProcessError):
                self.finish(_outcome(exc.returncode), **termination(exc.returncode))
            elif isinstance(exc, KeyboardInterrupt):
                self.finish("cancelled", exitCode=130)
        finally:
            try:
                super().__exit__(exc_type, exc, traceback)
            finally:
                if self.log:
                    self.log.close()

    @contextmanager
    def step(self, name, kind="test"):
        item = {"name": name, "kind": kind, "status": "running"}
        self.steps.append(item)
        self.update(steps=self.steps)
        start = time.monotonic_ns()
        before = self.wrong
        try:
            yield item
        except BaseException as error:
            item["status"] = "cancelled" if isinstance(error, KeyboardInterrupt) else "failed"
            raise
        else:
            if item["status"] == "running":
                item["status"] = "failed" if self.wrong > before else "passed"
        finally:
            item["durationMs"] = (time.monotonic_ns() - start) // 1_000_000
            self.update(steps=self.steps)

    def say(self, what, problems, seconds=None):
        self.wrong += len(problems)
        print(("WRONG " if problems else "ok    ") + what + (f"  ({seconds:.0f} s)" if seconds else ""), flush=True)
        for problem in problems:
            print(f"{what}: {problem}", file=self.diagnostics(), flush=True)
            print("      " + problem.replace("\n", "\n      "))

    def inspect(self, name, what, check, show_time=False):
        with self.step(name):
            begin = time.monotonic()
            self.say(what, check(), time.monotonic() - begin if show_time else None)

    def run(self, name, what, *command, cwd=".", env=None, kind="test", filters=None, checks=None,
            required=(), exact=False, validate=None):
        """Run one process as one step. With filters, each filter needs a passed case whose name
        contains it, even on exit code 0. An empty filter accepts any passed case. Ignored cases never count."""
        with self.step(name, kind) as item:
            index = len(self.steps) - 1
            begin = time.monotonic()
            log = self.diagnostics()
            print(f"--- {name} ---", file=log, flush=True)
            code, results = relay([shutil.which(command[0]) or command[0], *command[1:]],
                                  self._root / cwd, env, log)
            item["results"] = results.counts
            problems = []
            if code:
                item["status"] = _outcome(code)
                if not self.returncode or item["status"] == "cancelled":
                    self.returncode = code
                problems.append(f"Signal {-code}" if code < 0 else f"Exit code {code}")
            if filters is not None:
                evidence = results.evidence(filters)
                self.details[index] = {**({"checks": list(checks)} if checks else {}), "filters": evidence}
                for key, counts in evidence.items():
                    print(f"{name}: filter {key!r}: {counts['passed']} passed, {counts['failed']} failed, "
                          f"{counts['ignored']} ignored", file=log, flush=True)
                if not code:
                    problems += [f"Failed case {case}" for case, outcome in results.cases if outcome == "FAILED"]
                    problems += [f"No passed test matches {key}" if key else "No matching tests passed. Review the filter."
                                 for key, counts in evidence.items() if not counts["passed"]]
            if not code:
                if required or exact:
                    problems.extend(results.required_cases(required, exact=exact))
                if validate:
                    problems.extend(validate(results))
            self.say(what, problems, time.monotonic() - begin)
            if item["status"] == "cancelled":
                raise KeyboardInterrupt
            return not problems

    def report(self):
        """Steps for the JSON summary with the cases of each filter. Run history keeps its v1 step fields."""
        return [{**step, **self.details[index]} if index in self.details else step
                for index, step in enumerate(self.steps)]


def termination(code):
    return {"exitCode": code, "signal": -code} if code < 0 else {"exitCode": code}


def shell_code(code):
    if code < 0:
        return 128 - code
    if code == 0xC000013A:
        return 130
    return code if code <= 255 else 1
