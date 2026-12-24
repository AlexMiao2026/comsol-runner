"""Labels are stable across batches, changes of host and automatic retries."""
from collections import Counter
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROJECTS = {"q": "test Sonic", "h": "test others"}
PRIORITY = ("cutoff", "high", "medium", "low")
GROUPS = {"mix": range(1, 21), "link": range(21, 29), "cutoff": range(29, 39),
          "memory": range(39, 45), "errors": range(45, 49)}
SECONDS = {"S": 24, "M": 96, "L": 540, "XL": 1320}


@dataclass(frozen=True)
class Job:
    tag: int
    route: str
    priority: str
    duration: str
    work: str
    kind: str = "sweep"
    cores: int = 2
    memory: int = 4
    gpu: bool = False
    gate: bool = False
    case: str = "table"
    state: str = "done"
    attempts: int = 1

    @property
    def source(self):
        return self.route[0]

    @property
    def target(self):
        return self.route[1]

    @property
    def seconds(self):
        return SECONDS[self.duration] + (self.tag % 4) * 3


# q is the queue host, h the helper and * means the scheduler chooses.
JOBS = [
    *(Job(i, "q*", "medium", "S", f"Static mesh {i}", "load") for i in range(1, 5)),
    *(Job(i, "q*", "medium", "M", f"Eigenfrequencies {i}", "eigen") for i in range(5, 9)),
    *(Job(i, "q*", "medium", "L", f"Dense sweep {i}") for i in (9, 10)),
    Job(11, "qq", "high", "S", "Local reference"),
    Job(12, "hh", "high", "S", "Helper reference"),
    Job(13, "hq", "medium", "S", "GPU comparison", gpu=True),
    Job(14, "qh", "medium", "M", "Saved model"),
    Job(15, "qq", "low", "L", "Load sequence", "load", gate=True),
    Job(16, "hh", "low", "L", "Fine mesh", gate=True),
    Job(17, "qq", "high", "M", "Local priority change", cores=4),
    Job(18, "hh", "high", "M", "Helper priority change", cores=4),
    Job(19, "qq", "low", "S", "Image export", "images", cores=1),
    Job(20, "hh", "low", "S", "Table export", cores=1),
    Job(21, "qq", "high", "S", "Local control"),
    Job(22, "qh", "medium", "XL", "Long remote sweep", gate=True),
    Job(23, "hh", "low", "M", "Complete offline", gate=True),
    Job(24, "hq", "medium", "XL", "Recover solver", gate=True),
    Job(25, "qh", "high", "S", "Fixed offline target"),
    Job(26, "q*", "low", "S", "Use available host"),
    Job(27, "qh", "medium", "M", "Resume transfer", case="transfer"),
    Job(28, "hq", "high", "M", "Lost submission reply"),
    Job(29, "qq", "low", "L", "Older CPU", memory=3, gate=True, attempts=2),
    Job(30, "qq", "low", "L", "Newer CPU", memory=3, gate=True, attempts=3),
    Job(31, "hq", "medium", "L", "GPU holder", memory=3, gpu=True, gate=True, attempts=2),
    Job(32, "qq", "high", "L", "Protected CPU", memory=3, gate=True),
    Job(33, "q*", "cutoff", "S", "Use idle helper", memory=3),
    Job(34, "hq", "cutoff", "S", "Displace one", memory=3),
    Job(35, "qq", "cutoff", "M", "Displace two", cores=4, memory=3),
    Job(36, "hq", "cutoff", "M", "Take GPU", memory=3, gpu=True, gate=True),
    Job(37, "qq", "cutoff", "S", "Wait for GPU", memory=3, gpu=True),
    Job(38, "hq", "high", "S", "High must wait", memory=3),
    Job(39, "qq", "high", "L", "Unaffected reference", memory=2, gate=True),
    Job(40, "hq", "low", "M", "Kill oversized process tree", gate=True, state="failed"),
    Job(41, "qq", "medium", "S", "Reuse freed space"),
    Job(42, "q*", "medium", "M", "Retry on larger host", gate=True, attempts=2),
    Job(43, "qq", "medium", "M", "Late allocation failure", gate=True, case="late-memory", state="failed", attempts=2),
    Job(44, "hq", "low", "M", "Freeze and thaw", gate=True),
    Job(45, "q*", "medium", "S", "Missing completion", case="no-marker", state="failed"),
    Job(46, "hh", "low", "S", "Empty table", case="empty", state="failed"),
    Job(47, "hq", "medium", "M", "Keep partial model", gate=True, state="stopped"),
    Job(48, "qh", "high", "M", "Force stop", gate=True, state="stopped"),
]
BY_TAG = {job.tag: job for job in JOBS}


def validate():
    counts = {
        "tag": Counter(range(1, 49)),
        "priority": {"cutoff": 5, "high": 11, "medium": 21, "low": 11},
        "target": {"q": 23, "h": 11, "*": 14},
        "duration": {"S": 19, "M": 18, "L": 9, "XL": 2},
        "state": {"done": 42, "failed": 4, "stopped": 2},
    }
    for key, expected in counts.items():
        actual = Counter(getattr(job, key) for job in JOBS)
        if actual != expected:
            raise ValueError(f"Unexpected {key} counts: {actual}")
    if sum(j.attempts for j in JOBS) != 54:
        raise ValueError("Expected 54 solve attempts")


def replay(job, pace):
    ms = max(1600, round(job.seconds * pace * 1000))
    name = f"Case{job.tag:02}"
    header = f"//LAB {job.tag} {ms} {'hold' if job.gate else 'run'}\n//REPLAY {job.case}\n"
    if job.tag <= 10 or job.tag == 14:
        steps = 32 if job.tag in (9, 10) else 8 if job.kind == "sweep" else 1
        return name + ".mph", header + f"[study] std1 {job.kind} {steps}\n[file] tip.csv\n[file] field.png\n"
    # Use a different source snapshot per run. The runner reads the real script directives.
    source = (ROOT / "docs/agents/TipSweep.java").read_text("utf-8").replace("TipSweep", name)
    outputs = {19: "field.png", 20: "tip.csv", 46: "tip.csv"}.get(job.tag, "tip.csv field.png")
    source = source.replace("//RUN kind sweep", f"//RUN kind {job.kind}").replace("tip.csv field.png", outputs)
    return name + ".java", header + source
