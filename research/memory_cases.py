"""Measure how much memory COMSOL needs on this computer for models of known size.

    py -3 research/memory_cases.py              # all 32 standard cases, together 32 minutes of runs
    py -3 research/memory_cases.py cube-sweep   # only those whose name begins like this
    py -3 research/memory_cases.py --list       # the names, runs nothing

Each case is one COMSOL run of MemoryCases.java in backend/engine/src/memory. The results replace the
rows of the same cases in memory-cases.csv there, the table the runner starts with. Windows only: the
engine will do the same on the Mac.

RAM is what the run really occupied. Reserved is what Windows had to promise it, which counts
against RAM plus page file. A run that asks for more than is left ends with "Out of memory", even if
RAM is free. Both are needed to decide what fits.

Several cases run side by side, but only as many as fit. If other programs leave less than
KEEP_FREE, the newest case is ended and its row stays as it was.
"""

import csv
import ctypes as c
import ctypes.wintypes as w
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

MEMORY = Path(__file__).resolve().parents[1] / "backend" / "engine" / "src" / "memory"
SCRIPT = MEMORY / "MemoryCases.java"
TABLE = MEMORY / "memory-cases.csv"
COMSOL = Path(r"C:\Program Files\COMSOL\COMSOL64\Multiphysics\bin\win64")
COLUMNS = ("computer", "comsol", "shape", "study", "gpu", "cores", "n", "elements", "unknowns", "ram_gb", "reserved_gb", "gpu_gb", "seconds")
CORES = 4
SIDE_BY_SIDE = 5
KEEP_FREE = 5.0  # GB
FIRST_GUESS = 16.0  # GB for a case that is not in the table yet
GB = 1024**3

SIZES = {"cube": (8, 12, 16, 20), "plate": (30, 60, 90), "section": (100, 200)}
CASES = [(shape, study, n, "off") for shape, sizes in SIZES.items() for study in ("static", "sweep", "eigen") for n in sizes]
CASES += [("cube", "sweep", n, "on") for n in (8, 12, 16)] + [("plate", "sweep", n, "on") for n in (60, 90)]


# ------------------------------------------------------------------ Windows

kernel = c.WinDLL("kernel32", use_last_error=True)
psapi = c.WinDLL("psapi", use_last_error=True)
kernel.CreateJobObjectW.restype = kernel.OpenProcess.restype = w.HANDLE
kernel.CreateJobObjectW.argtypes = [c.c_void_p, w.LPCWSTR]
kernel.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
kernel.SetInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD]
kernel.QueryInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.c_void_p]
kernel.TerminateJobObject.argtypes = [w.HANDLE, w.UINT]
kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
kernel.CloseHandle.argtypes = [w.HANDLE]


class JobLimits(c.Structure):
    """JOBOBJECT_EXTENDED_LIMIT_INFORMATION; only the named fields are used."""
    _fields_ = [("times", c.c_longlong * 2), ("flags", w.DWORD), ("working_set", c.c_size_t * 2), ("processes", w.DWORD),
                ("affinity", c.c_size_t), ("classes", w.DWORD * 2), ("io", c.c_ulonglong * 6), ("process_limit", c.c_size_t),
                ("job_limit", c.c_size_t), ("peak_process", c.c_size_t), ("peak_job", c.c_size_t)]


class JobProcesses(c.Structure):
    _fields_ = [("assigned", w.DWORD), ("listed", w.DWORD), ("ids", c.c_size_t * 64)]


class ProcessMemory(c.Structure):
    _fields_ = [("size", w.DWORD), ("faults", w.DWORD), ("peak_ram", c.c_size_t), ("ram", c.c_size_t), ("rest", c.c_size_t * 6)]


class ComputerMemory(c.Structure):
    _fields_ = [("size", w.DWORD), ("load", w.DWORD), ("ram", c.c_ulonglong), ("ram_free", c.c_ulonglong),
                ("reservable", c.c_ulonglong), ("reservable_free", c.c_ulonglong), ("rest", c.c_ulonglong * 3)]


psapi.GetProcessMemoryInfo.argtypes = [w.HANDLE, c.POINTER(ProcessMemory), w.DWORD]


class Job:
    """A group of processes that ends together, also when this script ends. Windows refuses to reserve
    more than `cap` GB for it."""

    def __init__(self, process, cap=None):
        self.handle = kernel.CreateJobObjectW(None, None)
        limits = JobLimits(flags=0x2000)  # end all processes when the last handle closes
        if cap:
            limits.flags |= 0x200
            limits.job_limit = int(cap * GB)
        if not kernel.SetInformationJobObject(self.handle, 9, c.byref(limits), c.sizeof(limits)):
            raise c.WinError(c.get_last_error())
        if not kernel.AssignProcessToJobObject(self.handle, int(process._handle)):
            raise c.WinError(c.get_last_error())

    def now(self):
        """RAM in use and reserved memory at this moment."""
        found = JobProcesses()
        kernel.QueryInformationJobObject(self.handle, 3, c.byref(found), c.sizeof(found), None)
        ram = reserved = 0
        for number in found.ids[: found.listed]:
            process = kernel.OpenProcess(0x1000, False, number)
            if process:
                memory = ProcessMemory()
                memory.size = c.sizeof(memory)
                psapi.GetProcessMemoryInfo(process, c.byref(memory), memory.size)
                ram += memory.ram
                reserved += memory.rest[4]  # PagefileUsage
                kernel.CloseHandle(process)
        return ram / GB, reserved / GB

    def most_reserved(self):
        """The most that was reserved at one time."""
        limits = JobLimits()
        kernel.QueryInformationJobObject(self.handle, 9, c.byref(limits), c.sizeof(limits), None)
        return limits.peak_job / GB

    def end(self):
        kernel.TerminateJobObject(self.handle, 1)


def left():
    """GB that programs can still get: the smaller of free RAM and what can still be reserved."""
    memory = ComputerMemory()
    memory.size = c.sizeof(memory)
    kernel.GlobalMemoryStatusEx(c.byref(memory))
    return min(memory.ram_free, memory.reservable_free) / GB


def gpu_memory():
    answer = subprocess.run(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"], capture_output=True, text=True)
    return float(answer.stdout.split()[0]) / 1024


# ------------------------------------------------------------------ one case

def name_of(case):
    shape, study, n, gpu = case
    return f"{shape}-{study}-{n}" + ("-gpu" if gpu == "on" else "")


def compile_script(folder):
    source = folder / SCRIPT.name
    source.write_bytes(SCRIPT.read_bytes())
    subprocess.run([COMSOL / "comsolcompile.exe", source], cwd=folder, capture_output=True)
    if not source.with_suffix(".class").exists():
        sys.exit(f"{SCRIPT} does not compile.")
    return source.with_suffix(".class")


def arguments(case):
    return [f"{name}={value}" for name, value in zip(("shape", "study", "n", "gpu"), case)]


def start(script, parameters, folder, cores, output):
    """Start COMSOL with all of its files in `folder`. Its log is batch.log there."""
    return subprocess.Popen(
        [COMSOL / "comsolbatch.exe", "-classpathadd", script.parent, "-np", str(cores), "-prefsdir", folder / "prefs",
         "-configuration", folder / "configuration", "-data", folder / "data", "-tmpdir", folder / "tmp",
         "-recoverydir", folder / "recovery", "-batchlog", folder / "batch.log", "-nosave", "-inputfile", script, *parameters],
        cwd=folder, stdout=output, stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS)


def measure(case, script, folder):
    """Run one case. Returns its row, or None if it was ended because memory ran short."""
    shape, study, n, gpu = case
    folder.mkdir()
    before = gpu_memory() if gpu == "on" else 0
    begin = time.monotonic()
    with (folder / "script.log").open("w") as output:
        process = start(script, arguments(case), folder, CORES, output)
        job = Job(process)
        ram = on_gpu = 0.0
        while process.poll() is None:
            ram = max(ram, job.now()[0])
            if gpu == "on":
                on_gpu = max(on_gpu, gpu_memory() - before)
            if left() < KEEP_FREE:
                job.end()
                process.wait()
                return None
            time.sleep(0.25)
    printed = (folder / "script.log").read_text("utf-8", errors="replace")
    logged = (folder / "batch.log").read_text("utf-8", errors="replace")
    if "ALL DONE" not in printed or (gpu == "on") != ("Using cuDSS." in logged):
        sys.exit(f"{name_of(case)} failed:\n{printed[-1500:]}")
    found = lambda pattern, text: re.search(pattern, text, re.M)[1]
    return {
        "computer": found(r"^Running on (.+?)\.\s*$", logged), "comsol": found(r"(\d+\.\d+\.\d+\.\d+|Build: \d+)", logged),
        "shape": shape, "study": study, "gpu": gpu, "cores": CORES, "n": n,
        "elements": found(r"^\[elements\] (\d+)", printed), "unknowns": found(r"^\[unknowns\] (\d+)", printed),
        "ram_gb": f"{ram:.2f}", "reserved_gb": f"{job.most_reserved():.2f}", "gpu_gb": f"{on_gpu:.1f}" if gpu == "on" else "",
        "seconds": round(time.monotonic() - begin),
    }


# ------------------------------------------------------------------ all cases

def key(row):
    return row["shape"], row["study"], row["gpu"], int(row["n"])


def read_table():
    if not TABLE.exists():
        return {}
    with TABLE.open(newline="", encoding="utf-8") as file:
        return {key(row): row for row in csv.DictReader(file)}


def write_table(rows):
    with TABLE.open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, COLUMNS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows[k] for k in sorted(rows))


def side_by_side(needs, alone, work):
    """Call work(case) for every case, as many at a time as there is memory for. `needs` holds the GB
    each one reserves, `alone` the cases that must not have others beside them."""
    state = threading.Condition()
    running = set()

    def fits(case):
        # A run beside this one may not have taken yet what it is going to need.
        return not running or (not alone & (running | {case}) and len(running) < SIDE_BY_SIDE
                               and left() - sum(needs[other] for other in running) - needs[case] > KEEP_FREE)

    def go(case):
        with state:
            state.wait_for(lambda: fits(case))
            running.add(case)
        try:
            work(case)
        finally:
            with state:
                running.remove(case)
                state.notify_all()

    threads = [threading.Thread(target=go, args=(case,)) for case in needs]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()


def run_all(cases):
    rows = read_table()
    needs = {case: float(rows[known]["reserved_gb"]) if (known := (case[0], case[1], case[3], case[2])) in rows else FIRST_GUESS for case in cases}
    alone = {case for case in cases if case[3] == "on"}  # the GPU's memory is measured as a difference
    writing = threading.Lock()

    with tempfile.TemporaryDirectory(prefix="mc", ignore_cleanup_errors=True) as place:
        classes = Path(place) / "class"
        classes.mkdir()
        script = compile_script(classes)

        def work(case):
            row = measure(case, script, Path(place) / name_of(case))
            with writing:
                if row:
                    rows[key(row)] = row
                    write_table(rows)
                print(f"{name_of(case):<20}" + (f"{int(row['unknowns']):>10,} unknowns  RAM {row['ram_gb']:>6}  reserved {row['reserved_gb']:>6}  GPU {row['gpu_gb'] or '-':>5} GB  {row['seconds']:>4} s"
                                                 if row else "ended: other programs left too little memory"), flush=True)

        side_by_side(needs, alone, work)


if __name__ == "__main__":
    wanted = tuple(word for word in sys.argv[1:] if word != "--list")
    chosen = [case for case in CASES if not wanted or name_of(case).startswith(wanted)]
    if "--list" in sys.argv:
        print("\n".join(map(name_of, chosen)))
    elif not chosen:
        sys.exit("No case has such a name. --list shows them.")
    else:
        run_all(chosen)
