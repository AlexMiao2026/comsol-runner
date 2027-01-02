"""A bounded job with a known binary result and a measured execution interval."""

import hashlib
import json
import os
from pathlib import Path
import sysconfig
import time


params = json.loads(os.environ["COMSOLQ_PARAMS"])
start = time.monotonic_ns()
data = Path("input.bin").read_bytes()
print("COMSOLQ_PROGRESS 42 Processing input", flush=True)
# The intervals make simultaneous work and a still-running sibling observable.
time.sleep(float(params["seconds"]))
if params["seed_id"] == "failure":
    raise RuntimeError("deliberate worker failure")

reply = params["seed_id"].encode() + data[::-1]
Path("reply.bin").write_bytes(reply)
Path("report.json").write_text(json.dumps({
    "seed_id": params["seed_id"],
    "platform": sysconfig.get_platform(),
    "cores": os.environ["COMSOLQ_CORES"],
    "threads": os.environ["OMP_NUM_THREADS"],
    "start": start,
    "end": time.monotonic_ns(),
    "input": hashlib.sha256(data).hexdigest(),
    "output": hashlib.sha256(reply).hexdigest(),
}), encoding="utf-8")
