"""Step reporting for project and scenario checks."""

from contextlib import contextmanager
import re
import shutil
import subprocess
import time

from run_history import Run


class Checks(Run):
    """Track the fixed phases of a project or scenario run, independently of its console output."""

    def __init__(self, root, **metadata):
        super().__init__(root, "comsolrunner", **metadata)
        self.steps = []
        self.wrong = 0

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
            item["status"] = "failed" if self.wrong > before else "passed"
        finally:
            item["durationMs"] = (time.monotonic_ns() - start) // 1_000_000
            self.update(steps=self.steps)

    def say(self, what, problems, seconds=None):
        self.wrong += len(problems)
        print(("WRONG " if problems else "ok    ") + what + (f"  ({seconds:.0f} s)" if seconds else ""), flush=True)
        for problem in problems:
            print("      " + problem.replace("\n", "\n      "))

    def inspect(self, name, what, check, show_time=False):
        with self.step(name):
            begin = time.monotonic()
            self.say(what, check(), time.monotonic() - begin if show_time else None)

    def run(self, name, what, *command, cwd=".", env=None, show_output=False, kind="test",
            require_cases=False):
        with self.step(name, kind) as item:
            begin = time.monotonic()
            done = subprocess.run([shutil.which(command[0]) or command[0], *command[1:]], cwd=self._root / cwd, env=env,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
            if summaries := list(re.finditer(r"(?m)^Ran (\d+) tests? in ", done.stdout)):
                summary = summaries[-1]
                skipped = re.search(r"skipped=(\d+)", done.stdout[summary.end():])
                item["results"] = {"tests": int(summary[1]), "skipped": int(skipped[1]) if skipped else 0}
            if require_cases:
                counts = re.search(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored", done.stdout)
                if counts:
                    passed, failed, ignored = map(int, counts.groups())
                    item["results"] = {"tests": passed + failed + ignored, "failed": failed, "skipped": ignored}
            if require_cases and not done.returncode and not re.search(r"test result: ok\. [1-9]\d* passed", done.stdout):
                self.say(what, ["No matching tests passed. Review the filter."])
                return False
            self.say(what, [f"{' '.join(command)}\n" + "\n".join(done.stdout.strip().split("\n")[-40:])]
                     if done.returncode else [], time.monotonic() - begin)
            if show_output and done.returncode == 0:
                print(done.stdout.rstrip())
            return done.returncode == 0
