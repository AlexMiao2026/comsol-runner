"""Does the solver itself say how much memory it is going to need, and how early? COMSOL runs on this
computer, and the engine's rule is tried on it.

    py -3 research/memory_request.py                         # all cases that reserve 3 GB or more
    py -3 research/memory_request.py cube-sweep-16 cube-eigen-16 # only these
    py -3 research/memory_request.py --whole cube-sweep-16   # to the end instead of to the request
    py -3 research/memory_request.py --room 6 cube-sweep-16  # as if only 6 GB were free

A direct solver plans its factorization first. Then it knows what it needs, reserves all of it at
once and fills it slowly. The request is recognised by that jump: within one second the run reserves
more than all the RAM it has in use.

--room ends a run that asks for more than this and starts it again with the right number, which is
what the engine will do when a run does not fit beside the others.

The names are those of memory_cases.py --list. Every run has a cap, so that other programs can always
reserve SPARE GB. Windows only.
"""

import re
import sys
import tempfile
import threading
import time
from collections import deque
from pathlib import Path

import memory_cases as mc

LOOK = 0.25  # seconds between two looks; a small model fills its RAM within one second
LEAST = 3.0  # GB, less is never booked, so a smaller request does not matter
MARGIN = 1.3  # booked as a multiple of the request, also the cap of each run beside others here
SPARE = 4.0  # GB that other programs can always reserve
CORES = 8

UNKNOWNS = re.compile(r"degrees of freedom solved for: (\d+)")


def known_ends():
    """What each case needs in the end: GB of RAM and GB reserved."""
    return {mc.name_of((r["shape"], r["study"], int(r["n"]), r["gpu"])): (float(r["ram_gb"]), float(r["reserved_gb"])) for r in mc.read_table().values()}


def first_factorization_over(log):
    """True once the log names another step after `Matrix factorization`."""
    steps = [line for line in log.splitlines() if "Current Progress" in line]
    begun = next((i for i, line in enumerate(steps) if "Matrix factorization" in line), None)
    return begun is not None and any("Matrix factorization" not in line for line in steps[begun:])


def watch(script, parameters, folder, cap, room=None, whole=False):
    """One run. Returns what was seen: seconds after the start and GB."""
    folder.mkdir()
    log = folder / "batch.log"
    seen = {}
    begin = time.monotonic()
    with (folder / "script.log").open("w") as output:
        process = mc.start(script, parameters, folder, CORES, output)
        job = mc.Job(process, cap)
        most_ram = 0.0
        last_second = deque()
        jump = None
        while process.poll() is None:
            seconds = time.monotonic() - begin
            ram, reserved = job.now()
            most_ram = max(most_ram, ram)
            last_second.append((seconds, reserved))
            while last_second[0][0] < seconds - 1 - LOOK / 2:
                last_second.popleft()
            text = log.read_text("utf-8", errors="replace") if log.exists() else ""
            if "unknowns" not in seen and (match := UNKNOWNS.search(text)):
                seen["unknowns"] = (seconds, int(match[1]))
            if jump and "request" not in seen and seconds >= jump[0] + 1:  # one second later it is complete
                seen["request"] = (*jump, job.most_reserved())
                if room and job.most_reserved() > room or not (room or whole):
                    job.end()
                    process.wait()
                    break
            if "unknowns" in seen and not jump and reserved >= LEAST and reserved - min(gb for _, gb in last_second) >= ram:
                jump = (seconds, ram)
            if room and ram > room:  # the RAM is used up before the solver has asked
                seen["request"] = (seconds, ram, job.most_reserved())
                job.end()
                process.wait()
                break
            if "first solve" not in seen and first_factorization_over(text):
                seen["first solve"] = (seconds, most_ram, job.most_reserved())
            time.sleep(LOOK)
        if jump and "request" not in seen:  # it ended within that second
            seen["request"] = (*jump, job.most_reserved())
        seen["end"] = (time.monotonic() - begin, most_ram, job.most_reserved())
    said = (folder / "script.log").read_text("utf-8", errors="replace") + (log.read_text("utf-8", errors="replace") if log.exists() else "")
    seen["trouble"] = next((line.strip() for line in said.splitlines() if "out of memory" in line.lower()), "")
    return seen


def describe(name, seen, ends):
    """One line about a run, with the GB it needs in the end."""
    ram, reserved = ends
    line = f"{name:<18}"
    if "unknowns" in seen:
        line += f"{seen['unknowns'][1]:>10,} unknowns, known after {seen['unknowns'][0]:3.0f} s. "
    if "request" in seen:
        seconds, then, asked = seen["request"]
        line += (f"Asked after {seconds:3.0f} s, RAM {then:4.1f}: {asked:5.1f} GB. In the end RAM {ram:5.1f}, reserved {reserved:5.1f}, "
                 f"so {max(ram, reserved) / asked:.2f} times as much{'' if reserved <= MARGIN * asked else f', MORE THAN {MARGIN}'}")
    else:
        line += f"No request seen. In the end RAM {ram:.1f}, reserved {reserved:.1f}"
    if "first solve" in seen:
        line += "\n" + " " * 18 + "First solve over after {:.0f} s: RAM {:.1f}, reserved {:.1f}".format(*seen["first solve"])
    return line + (f"\n{' ' * 18}{seen['trouble']}" if seen["trouble"] else "")


def main():
    options = sys.argv[1:]
    room = float(options.pop(options.index("--room") + 1)) if "--room" in options else None
    whole = "--whole" in options
    names = [word for word in options if not word.startswith("--")]
    ends = known_ends()
    cases = {mc.name_of(case): case for case in mc.CASES}
    chosen = names or [name for name, (_, reserved) in ends.items() if reserved >= LEAST]
    if unknown := [name for name in chosen if name not in ends]:
        sys.exit(f"No case is called {unknown[0]}. memory_cases.py --list shows the names.")
    needs = {name: MARGIN * ends[name][1] for name in chosen}
    possible = mc.left() - SPARE
    for name in [name for name in chosen if ends[name][1] > possible]:
        print(f"{name:<18}left out: it reserves {ends[name][1]:.1f} GB, and only {possible:.1f} are free")
        chosen.remove(name)
    printing = threading.Lock()
    results = []  # what was seen of each run, and what it needs in the end

    with tempfile.TemporaryDirectory(prefix="mr", ignore_cleanup_errors=True) as place:
        place = Path(place)
        (place / "class").mkdir()
        script = mc.compile_script(place / "class")
        alone = {name for name in chosen if name.endswith("-gpu")}

        def work(name):
            cap = min(needs[name], possible)
            run = lambda folder, **how: watch(script, mc.arguments(cases[name]), place / folder, cap, **how)
            seen = run(name, room=room, whole=whole)
            final = seen["end"][1:] if whole else ends[name]
            lines = [describe(name, seen, final)]
            if room and "request" in seen and seen["request"][2] > room:
                booked = MARGIN * seen["request"][2]
                lines.append(f"{' ' * 18}Only {room:.0f} GB are free, so it was ended after {seen['end'][0]:.0f} s. Started again with {booked:.1f} GB.")
                again = run(name + "-again", whole=True)
                seconds, ram, reserved = again["end"]
                lines.append(f"{' ' * 18}The second run took {seconds:.0f} s, RAM {ram:.1f}, reserved {reserved:.1f}: {'enough' if reserved <= booked else 'NOT ENOUGH'}. {again['trouble']}")
            with printing:
                results.append((seen, final))
                print("\n".join(lines), flush=True)

        mc.side_by_side({name: needs[name] for name in chosen}, alone, work)
    summarise(results)


def summarise(results):
    asked = [(*seen["request"], seen["unknowns"][0], max(final)) for seen, final in results if "request" in seen]
    print(f"\nThe request was seen in {len(asked)} of {len(results)} runs", end="")
    if asked:
        waited = sorted(seconds - known for seconds, _, _, known, _ in asked)
        factors = [needed / gb for _, _, gb, _, needed in asked]
        print(f", {waited[0]:.0f} to {waited[-1]:.0f} s after the number of unknowns. In the end the runs needed {min(factors):.2f} to {max(factors):.2f} times "
              f"as much, so {MARGIN} times is enough for {sum(factor <= MARGIN for factor in factors)}", end="")
    print(".")


if __name__ == "__main__":
    main()
