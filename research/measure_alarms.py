"""Test the runner's alarm rules on every recorded run in the folder around this repository.

    py -3 research/measure_alarms.py

An alarm is only useful when it stays silent in good runs. For each rule the script counts how
often it would have rung in runs that ended well, and in runs that failed.

It only reads.
"""

import json
import re
import statistics
from datetime import datetime

from measure_history import SHORTEST, by_setup, files_in, read_log

QUIET = 0.2  # cores; below this COMSOL counts as idle
SLOW = 1.5  # times the longest earlier run of the same setup
MANY = 15  # iterations of one nonlinear solve; COMSOL gives up at 25 by default

FAILED = re.compile(r"Failed to find a solution|Returned solution is not converged|Maximum number of Newton iterations")


def longest_quiet(path):
    """Longest time between two samples in which COMSOL was busy, and the usual time between
    samples, both in seconds. None if it was busy in fewer than two samples."""
    samples = [json.loads(line) for line in path.read_text("utf-8").splitlines()]
    samples = [s for s in samples if "comsolCpuPercent" in s]
    times = [datetime.fromisoformat(s["utc"].replace("Z", "+00:00")).timestamp() for s in samples]
    busy = [t for t, s in zip(times, samples) if s["comsolCpuPercent"] >= QUIET * 100]
    if len(busy) < 2:
        return None
    every = statistics.median(b - a for a, b in zip(times, times[1:]))
    return max(b - a for a, b in zip(busy, busy[1:])), every


def report_quiet():
    found = [quiet for path in files_in("*resources*.jsonl") if (quiet := longest_quiet(path))]
    longest = max(quiet for quiet, _ in found)
    print(f"Idle: {len(found)} resource recordings, sampled every {statistics.median(every for _, every in found):.0f} s")
    print(f"  longest time between two samples with COMSOL busy: {longest:.0f} s, so it was never idle for a whole sample")


def report_slow():
    logs = [log for path in files_in("*.log") if (log := read_log(path)) and log["seconds"] >= SHORTEST]
    same = by_setup(logs)
    ratios = [log["seconds"] / max(other["seconds"] for other in same[log["setup"]] if other is not log)
              for log in logs if len(same[log["setup"]]) > 1]
    rung = sorted((ratio for ratio in ratios if ratio > SLOW), reverse=True)
    print(f"Slower than usual: over {SLOW} times the longest other run of the same setup")
    print(f"  rings in {len(rung)} of {len(ratios)} runs; they took {', '.join(f'{ratio:.1f}' for ratio in rung)} times as long")


def iterations(path):
    """Highest iteration number of any nonlinear solve, where in the log the alarm rings, and
    where the log reports the failure. Both places are shares of the lines, or None."""
    lines = path.read_text("utf-8", errors="replace").splitlines()
    inside, highest, rings, failed = False, 0, None, None
    for number, line in enumerate(lines):
        if line.startswith("Iter ") and "SolEst" in line:
            inside = True
        elif line.startswith("<---- "):
            inside = False
        elif FAILED.search(line):
            failed = failed or number
        elif inside and (match := re.match(r"\s+(\d+)\s+[\d.e+-]+\s", line)):
            highest = max(highest, int(match[1]))
            if highest >= MANY and rings is None:
                rings = number
    if not highest:
        return None
    return highest, rings and rings / len(lines), failed and failed / len(lines)


def report_convergence():
    found = [result for path in files_in("*.log") if (result := iterations(path))]
    good = [result for result in found if result[2] is None]
    bad = [result for result in found if result[2] is not None]
    print(f"Hard to converge: one solve reaches iteration {MANY}")
    print(f"  rings in {sum(highest >= MANY for highest, *_ in good)} of {len(good)} good runs and in {sum(highest >= MANY for highest, *_ in bad)} of {len(bad)} failed ones")
    for _, rings, failed in bad:
        if rings:
            print(f"  failed run: rang {rings:.0%} into the log, COMSOL gave up at {failed:.0%}")


if __name__ == "__main__":
    report_quiet()
    report_slow()
    report_convergence()
