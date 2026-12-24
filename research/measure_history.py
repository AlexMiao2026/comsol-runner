"""Test the runner's rules for progress, time left and memory on every COMSOL batch log in a folder.

    py -3 research/measure_history.py            # the folder around this repository
    py -3 research/measure_history.py FOLDER     # another one

Progress: COMSOL prints a time stamp at the start and end of each solver block. At each of
them the script takes the value a method would have shown and compares it with the share of
the run time that had really passed. The result for one log is its largest gap, in
percentage points. The total number of steps is taken as known, as it is for a submitted job.

Load ramps and time-dependent solves: one solve goes through many values, and the solver adds
values of its own. Can COMSOL's percentage be used there instead?

Time left: did the range the runner shows contain the time that was really left?

Memory: would the amount the runner books have been enough? For a model that never ran it first
knows only the number of unknowns, which COMSOL prints before the first solve. When does it do that?
How good is a booking corrected after the first solve? And how many models that ran well would have
been refused if the estimate had the last word?

Saving: how long did COMSOL take to save a model?

It only reads.
"""

import csv
import math
import os
import re
import statistics
import sys
from collections import Counter, defaultdict, namedtuple
from datetime import datetime
from pathlib import Path

AROUND = Path(__file__).resolve().parents[2]  # holds this repository and the projects with their logs
SHORTEST = 30  # seconds; shorter logs say little about progress
ENOUGH = 4  # steps a log needs before counting them is tried
KNOWN = 1.3  # memory booked for a setup that ran before, as a multiple of its highest peak
FLAT = 16  # GB for every model that never ran, as in the first design
LEAST = 3  # GB, the least that is booked; bookings are whole GB
EMPTY = 0.7  # GB COMSOL takes before the size of a model counts
SIMILAR = 1.5  # how many times larger or smaller a similar model may be
LARGE = 200_000  # unknowns
FIRST = {"Windows": 1.3, "Mac": 1.7}  # booked after the first solve, as a multiple of what it took
LIMIT = {"Windows": 51, "Mac": 38}  # GB for COMSOL, four fifths of the RAM
CASES = Path(__file__).resolve().parents[1] / "backend" / "engine" / "src" / "memory" / "memory-cases.csv"
STEP_RANGE = 0.10  # half of the shown range as a share of the time left, but at least one step
RUN_RANGE = 0.13  # the same as a share of the usual run time, when no steps are known

BLOCK = re.compile(r"^<---- (.+?) in ")
PERCENT = re.compile(r"Current Progress:\s+(\d+) %")
RAMP = re.compile(r"^Continuation parameter (?!stepsize)\S+ = ")
STAMP = re.compile(r"^(?:Started|Ended) at (.+?)\.\s*$")
MACHINE = re.compile(r"^Running on (.+?)\.\s*$")
CORES = re.compile(r"with (\d+) cores? in total")
UNKNOWNS = re.compile(r"degrees of freedom solved for: (\d+)")
MEMORY = re.compile(r"^Memory: \d+/(\d+)(?: \d+/(\d+))?")  # most RAM, most reserved; on the Mac the second is the address space
FINISHED = re.compile(r"^(?:Total time|Class run time)")
SAVED = re.compile(r"^Save time: (\d+) s\.")
SCRIPT = re.compile(r"^Running: .*?([^/\\]+)\.class")
HEAD = re.compile(r"^\w{3} (\w{3}) (\d+) (\d\d:\d\d:\d\d) \w+ (\d{4})$")  # when COMSOL started
FORMATS = ("%b %d, %Y, %I:%M:%S %p", "%b %d, %Y %I:%M:%S %p", "%d-%b-%Y %H:%M:%S", "%Y-%m-%d %H:%M:%S")


Model = namedtuple("Model", "system study gpu script unknowns")


def files_in(pattern, folder=AROUND):
    # Windows needs the prefix for paths of more than 260 characters.
    root = Path(f"\\\\?\\{folder}") if os.name == "nt" else folder
    return root.rglob(pattern)


def parse_time(text):
    text = text.replace("\u202f", " ").replace("\xa0", " ")
    for form in FORMATS:
        try:
            return datetime.strptime(text, form)
        except ValueError:
            continue
    return None


def read_log(path):
    """Return what the log says at each time stamp, or None if it is not a COMSOL batch log."""
    marks = []
    solves = []  # COMSOL's percentage inside each solver block
    saves = []  # seconds for each saved model
    solve = None
    block = machine = cores = script = None
    studies = set()
    started = sized = None  # sized: seconds until COMSOL printed the number of unknowns, and GB used by then
    steps = blocks = percent = restarts = unknowns = peak = reserved = 0
    in_parameters = gpu = finished = False
    factorizing = first = None  # first: GB of RAM and GB reserved when the first factorization of the largest model was over
    for line in path.read_text("utf-8", errors="replace").splitlines():
        # A sweep prints one or more "Parameter name = value" lines before each step.
        parameters = line.startswith("Parameter ")
        if parameters and not in_parameters and block and "Compile" not in block and "Dependent" not in block:
            steps += 1
        in_parameters = parameters
        if parameters:
            continue
        if match := BLOCK.match(line):
            block = match[1]
            if block.startswith("Compile Equations: "):
                studies.add(block.split(": ")[1])
            solve = {"name": block, "values": 0, "reached": 0, "at_last_value": 0, "fell": False}
            solves.append(solve)
            blocks += "Solver" in block
        elif match := PERCENT.search(line):
            restarts += int(match[1]) < percent - 5
            percent = int(match[1])
            # A long factorization has several such lines. It is over when a line names another step.
            factorizing = "Matrix factorization" in line or (None if factorizing is None else False)
            if solve:
                solve["fell"] |= percent < solve["reached"] - 1
                solve["reached"] = max(solve["reached"], percent)
        elif solve and RAMP.match(line):
            solve["values"] += 1
            solve["at_last_value"] = solve["reached"]
        elif match := STAMP.match(line):
            if line.startswith("Ended"):
                solve = None
            if time := parse_time(match[1]):
                marks.append((time, steps, blocks, percent))
        elif match := MEMORY.match(line):
            peak = max(peak, int(match[1]) / 1024)
            reserved = max(reserved, int(match[2] or 0) / 1024)
            if factorizing is False and first is None:
                first = peak, reserved
        elif match := SAVED.match(line):
            saves.append(int(match[1]))
        elif match := UNKNOWNS.search(line):
            if int(match[1]) > unknowns:
                unknowns = int(match[1])
                factorizing = first = None
            if sized is None and started and marks:
                sized = ((marks[-1][0] - started).total_seconds(), peak)
        elif match := CORES.search(line):
            cores = int(match[1])
        elif match := MACHINE.match(line):
            machine = match[1]
        elif match := SCRIPT.match(line):
            script = match[1]
        elif started is None and (match := HEAD.match(line)):
            started = datetime.strptime(" ".join(match.groups()), "%b %d %H:%M:%S %Y")
        elif line.startswith("Using cuDSS"):
            gpu = True
        elif FINISHED.match(line):
            finished = True
    if not percent:
        return None
    begin = marks[0][0] if marks else None
    seconds = (marks[-1][0] - begin).total_seconds() if marks else 0
    marks = [((time - begin).total_seconds(), *rest) for time, *rest in marks]
    return {
        "seconds": seconds,
        "marks": [mark for mark in marks if 0 < mark[0] < seconds],
        "steps": steps,
        "blocks": blocks,
        "solves": solves,
        "saves": saves,
        "restarts": restarts,
        "peak": peak,
        "reserved": reserved,
        "first": first,
        "finished": finished,
        "unknowns": unknowns,
        "machine": machine,
        "sized": sized,
        "model": Model("Mac" if machine and machine.startswith("Apple") else "Windows", kind_of(studies), gpu, script, unknowns),
        "setup": (machine, cores, gpu, unknowns, steps, blocks),
    }


def kind_of(studies):
    for word, kind in (("Eigen", "eigen"), ("Frequency", "sweep"), ("Time", "time")):
        if any(word in study for study in studies):
            return kind
    return "static"


def largest_gap(log, shown):
    return max(abs(shown(*mark) - mark[0] / log["seconds"]) for mark in log["marks"]) * 100


def nine_of_ten(values):
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(0.9 * len(ordered)))]


def describe(title, gaps):
    print(f"    {title:<34} median {statistics.median(gaps):3.0f}   9 of 10 logs within {nine_of_ten(gaps):3.0f}")


def by_setup(logs):
    groups = defaultdict(list)
    for log in logs:
        groups[log["setup"]].append(log)
    return groups


def report_progress(found):
    found = [log for log in found if log["seconds"]]
    logs = [log for log in found if log["seconds"] >= SHORTEST and log["marks"]]
    stepped = [log for log in logs if log["steps"] >= ENOUGH]
    blocked = [log for log in logs if log["steps"] < ENOUGH <= log["blocks"]]
    single = len(logs) - len(stepped) - len(blocked)

    def percent_gaps(some):
        return [largest_gap(log, lambda t, steps, blocks, percent: percent / 100) for log in some]

    print(f"{len(found)} timed batch logs, {len(logs)} of them at least {SHORTEST} s long")
    lengths = Counter(sum(log["seconds"] >= limit for limit in (120, 600, 3600)) for log in found)
    print(f"run time: {lengths[0]} under 2 min, {lengths[1]} of 2 to 10 min, {lengths[2]} of 10 to 60 min, {lengths[3]} over 1 h")
    print(f"COMSOL's percent fell back at least once in {sum(log['restarts'] > 0 for log in logs)} of {len(logs)}")
    print("\nLargest gap to the real share of time, in percentage points")
    print(f"  {len(stepped)} logs with at least {ENOUGH} parameter steps")
    describe("counting steps", [largest_gap(log, lambda t, steps, blocks, percent: steps / log["steps"]) for log in stepped])
    describe("COMSOL's percent", percent_gaps(stepped))
    print(f"  {len(blocked)} logs with at least {ENOUGH} solver blocks instead")
    describe("counting blocks", [largest_gap(log, lambda t, steps, blocks, percent: blocks / log["blocks"]) for log in blocked])
    describe("COMSOL's percent", percent_gaps(blocked))
    print(f"  {single} logs with fewer steps and blocks: nothing to count")

    same = by_setup(logs)
    repeated = [log for group in same.values() if len(group) > 1 for log in group]

    def from_others(log):
        usual = statistics.median(other["seconds"] for other in same[log["setup"]] if other is not log)
        return largest_gap(log, lambda t, *_: min(1, t / usual))

    print(f"  {len(repeated)} logs whose setup ran more than once")
    describe("time against the other runs", [from_others(log) for log in repeated])
    describe("COMSOL's percent", percent_gaps(repeated))


def report_ramps(found):
    ramps = [solve for log in found for solve in log["solves"] if solve["values"] >= ENOUGH]
    timed = [solve for log in found for solve in log["solves"] if solve["name"].startswith("Time-Dependent")]
    print(f"\n{len(ramps)} load ramps, solves that go through at least {ENOUGH} load values, and {len(timed)} time-dependent solves")
    print(f"  COMSOL's percent fell back inside {sum(ramp['fell'] for ramp in ramps)} and {sum(solve['fell'] for solve in timed)} of them")
    stuck = max(ramps, key=lambda ramp: ramp["values"] / (ramp["at_last_value"] + 1))
    print(f"  counting values misleads: one ramp got stuck at {stuck['at_last_value']} % after {stuck['values']} of them")


def report_time_left(found):
    logs = [log for log in found if log["seconds"] >= SHORTEST and log["marks"]]
    print("\nTime left: the shown range contained the real time")

    tried = held = 0
    for log in logs:
        if log["steps"] < ENOUGH:
            continue
        for moment in (0.25, 0.5, 0.75, 0.9):
            passed = [mark for mark in log["marks"] if mark[0] >= moment * log["seconds"] and 2 <= mark[1] < log["steps"]]
            if passed:
                time, steps, *_ = passed[0]
                left = time / steps * (log["steps"] - steps)
                tried += 1
                held += abs(log["seconds"] - time - left) <= max(STEP_RANGE * left, time / steps)
    print(f"  from the finished steps, {STEP_RANGE:.0%} of the time left: {held} of {tried} moments")

    same = by_setup(logs)
    usual = [(log["seconds"], statistics.median(other["seconds"] for other in same[log["setup"]] if other is not log))
             for log in logs if len(same[log["setup"]]) > 1]
    held = sum(abs(seconds - middle) <= RUN_RANGE * middle for seconds, middle in usual)
    print(f"  from earlier runs only, {RUN_RANGE:.0%} of the usual run time: {held} of {len(usual)} logs")


def report_memory(found):
    logs = [log for log in found if log["peak"] and log["unknowns"]]
    peaks = [log["peak"] for log in logs]
    print(f"\nPeak memory of {len(logs)} logs: median {statistics.median(peaks):.1f} GB, 9 of 10 within {nine_of_ten(peaks):.1f} GB, highest {max(peaks):.1f} GB")
    same = by_setup(logs)
    ratios = [log["peak"] / max(other["peak"] for other in same[log["setup"]] if other is not log)
              for log in logs if len(same[log["setup"]]) > 1]
    print(f"  setup ran before: {KNOWN} times the highest other peak was enough in {sum(ratio <= KNOWN for ratio in ratios)} of {len(ratios)}")
    report_new_models(logs)
    report_first_solve(logs)
    report_sizing(logs)


def scaled(gb, unknowns, wanted):
    """The memory of a run, carried over to another size. Upwards it grows faster than the size."""
    return EMPTY + (gb - EMPTY) * (wanted / unknowns) ** (1.2 if wanted > unknowns else 1)


def standard_case(kind, unknowns):
    """GB from the standard case that needs the most, a cube, between the two nearest sizes."""
    with CASES.open(newline="", encoding="utf-8") as file:
        cube = sorted((int(row["unknowns"]), float(row["ram_gb"])) for row in csv.DictReader(file)
                      if (row["shape"], row["study"], row["gpu"]) == ("cube", "static" if kind == "time" else kind, "off"))
    above = next((i for i in range(1, len(cube)) if unknowns <= cube[i][0]), len(cube) - 1)
    (small, low), (large, high) = cube[above - 1: above + 1]
    power = math.log((high - EMPTY) / (low - EMPTY)) / math.log(large / small)
    return EMPTY + (high - EMPTY) * (unknowns / large) ** power


def booked(model, highest):
    """What the runner books for a model that never ran, and where the number comes from."""
    others = [other for other in highest if other != model and other[:3] == model[:3]]
    same_script = [other for other in others if other.script == model.script]
    similar = [other for other in others if 1 / SIMILAR <= other.unknowns / model.unknowns <= SIMILAR]
    if same_script:
        nearest = min(same_script, key=lambda other: abs(math.log(other.unknowns / model.unknowns)))
        source, gb = "same script, other size", scaled(highest[nearest], nearest.unknowns, model.unknowns)
    elif similar:
        source, gb = "similar size and study", max(scaled(highest[other], other.unknowns, model.unknowns) for other in similar)
    else:
        source, gb = "standard case", standard_case(model.study, model.unknowns)
    return source, whole_gb(KNOWN * gb)


def report_new_models(logs):
    highest = defaultdict(float)
    for log in logs:
        highest[log["model"]] = max(highest[log["model"]], log["peak"])
    needed = sum(highest.values())
    print(f"  {len(highest)} models as if they had never run. They needed {needed:.0f} GB together")
    print(f"    {FLAT} GB for each: enough in {sum(gb <= FLAT for gb in highest.values())}, {FLAT * len(highest)} GB booked")
    found = defaultdict(list)
    for model, gb in highest.items():
        source, booking = booked(model, highest)
        found[source].append((gb, booking))
    every = [pair for pairs in found.values() for pair in pairs]
    print(f"    from the number of unknowns: enough in {sum(gb <= booking for gb, booking in every)}, {sum(booking for _, booking in every):.0f} GB booked")
    for source, pairs in found.items():
        print(f"      {source}: enough in {sum(gb <= booking for gb, booking in pairs)} of {len(pairs)}")
    per_million = [gb / model.unknowns * 1e6 for model, gb in highest.items() if model.unknowns >= 50_000]
    print(f"    the number alone does not tell: {min(per_million):.0f} to {max(per_million):.0f} GB per million unknowns in models of 50,000 or more")


def whole_gb(gb):
    return max(LEAST, math.ceil(gb))


def report_first_solve(logs):
    highest = defaultdict(float)
    worst = {}  # of each model the run that grew the most after its first solve
    for log in logs:
        model = log["model"]
        highest[model] = max(highest[model], log["peak"])
        if log["first"] and (model not in worst or log["peak"] / log["first"][0] > worst[model]["peak"] / worst[model]["first"][0]):
            worst[model] = log
    print(f"  {len(worst)} of these models have a first solve in the log. They needed {sum(highest[m] for m in worst):.0f} GB together")

    def show(name, bookings):
        print(f"    {name}: enough in {sum(highest[m] <= gb for m, gb in bookings.items())}, {sum(bookings.values()):.0f} GB booked")

    estimates = {m: booked(m, highest)[1] for m in worst}
    corrected = {m: whole_gb(FIRST[m.system] * log["first"][0]) for m, log in worst.items()}
    show("estimate from the number of unknowns", estimates)
    show("corrected after the first solve", corrected)
    show("the same, factor learnt from the other scripts", {m: whole_gb(learnt(m, worst, highest) * log["first"][0]) for m, log in worst.items()})
    for model, gb in corrected.items():
        if highest[model] > gb:
            print(f"      too small: {model.system} {model.study} {model.script}{' with the GPU' if model.gpu else ''}, {model.unknowns:,} unknowns, {gb} GB booked, {highest[model]:.1f} needed")
    windows = [log for m, log in worst.items() if m.system == "Windows"]
    print(f"    reserved memory on Windows, corrected after the first solve: enough in {sum(log['reserved'] <= whole_gb(FIRST['Windows'] * log['first'][1]) for log in windows)} of {len(windows)}")

    print("    models that ran to their end, but would have been refused by an estimate, by both computers and by their own")
    ended = {log["model"] for log in logs if log["finished"] and log["peak"] <= LIMIT[log["model"].system]}
    cube = {m: whole_gb(KNOWN * standard_case(m.study, m.unknowns)) for m in ended}
    for name, bookings in (("nothing but the standard cube", cube), ("the estimate", {m: booked(m, highest)[1] for m in ended}), ("corrected after the first solve", {m: corrected.get(m, 0) for m in ended})):
        print(f"      {name}: {sum(gb > max(LIMIT.values()) for gb in bookings.values())} and {sum(gb > LIMIT[m.system] for m, gb in bookings.items())}")


def learnt(model, worst, highest):
    """The factor that would have been enough for 95 % of the models of other scripts on this computer."""
    ratios = sorted(1 if highest[other] <= LEAST else highest[other] / log["first"][0] for other, log in worst.items()
                    if other.system == model.system and other.script != model.script)
    return max(1, ratios[math.ceil(0.95 * len(ratios)) - 1])


def report_sizing(logs):
    large = [log["sized"] for log in logs if log["sized"] and log["unknowns"] >= LARGE]
    seconds, gb = zip(*large)
    print(f"  the number of unknowns of {len(large)} runs of models over {LARGE:,}: printed after {statistics.median(seconds):.0f} s, 9 of 10 within {nine_of_ten(seconds):.0f} s, longest {max(seconds):.0f} s")
    print(f"    COMSOL had used {statistics.median(gb):.1f} GB by then, 9 of 10 within {nine_of_ten(gb):.1f} GB, most {max(gb):.1f} GB")
    solved = [log["sized"][0] + log["seconds"] / log["steps"] for log in logs if log["sized"] and log["steps"] and log["seconds"] > 60 and log["peak"] >= 5]
    print(f"  the first step of {len(solved)} runs that needed 5 GB or more was over after about {statistics.median(solved):.0f} s, 9 of 10 within {nine_of_ten(solved):.0f} s")


def report_saves(found):
    saves = [seconds for log in found for seconds in log["saves"]]
    shares = [sum(log["saves"]) / log["seconds"] for log in found if log["saves"] and log["seconds"] >= SHORTEST]
    print(f"\n{len(saves)} saved models: median {statistics.median(saves):.0f} s, 9 of 10 within {nine_of_ten(saves)} s, longest {max(saves)} s")
    print(f"  share of the run time in logs of at least {SHORTEST} s: 9 of 10 within {nine_of_ten(shares):.1%}")


def main():
    folder = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else AROUND
    found = [log for log in map(read_log, files_in("*.log", folder)) if log]
    report_progress(found)
    report_ramps(found)
    report_time_left(found)
    report_memory(found)
    report_saves(found)


if __name__ == "__main__":
    main()
