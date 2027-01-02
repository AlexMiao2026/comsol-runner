"""One self-contained Python job. The worker experiment never accepts user code."""
import time

ENTRY_NS = time.time_ns()

import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import threading

LIMITS = ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS", "OMP_THREAD_LIMIT",
          "VECLIB_MAXIMUM_THREADS", "NUMEXPR_NUM_THREADS", "BLIS_NUM_THREADS", "NUMEXPR_MAX_THREADS")


def libraries():
    start = time.perf_counter()
    import numpy as np
    split = time.perf_counter()
    import scipy
    import scipy.fft
    end = time.perf_counter()
    return np, scipy, {"numpyMs": (split - start) * 1000, "scipyWithFftMs": (end - split) * 1000}


def blas(module):
    config = getattr(getattr(module, "__config__", None), "CONFIG", {})
    dependency = config.get("Build Dependencies", {}).get("blas") or {}
    return {key: dependency.get(key) for key in ("name", "version")}


def pools():
    # Accelerate may be absent from threadpoolctl. The timed kernels measure the process itself.
    try:
        from threadpoolctl import threadpool_info
    except ModuleNotFoundError:
        return None
    return [{key: pool.get(key) for key in ("internal_api", "version", "num_threads")}
            for pool in threadpool_info()]


def kernel(operation, iterations):
    operation()
    start = time.perf_counter()
    process = time.process_time()
    main = time.thread_time()
    for _ in range(iterations):
        output = operation()
    main = time.thread_time() - main
    process = time.process_time() - process
    wall = time.perf_counter() - start
    return dict(iterations=iterations, wallS=wall, cpuS=process, mainThreadCpuS=main,
                cpuPerWall=process / wall, value=float(output[0, 0].real))


def compute(seed, scale, start_at):
    np, scipy, imports = libraries()
    rng = np.random.default_rng(seed)
    a, b = rng.random((2, 768, 768))
    product = np.empty_like(a)
    field = rng.random((512, 512))
    ready = time.time_ns()
    if start_at > ready:
        delay = (start_at - ready) / 1e9
        if delay > 30:
            raise RuntimeError("The synchronized start exceeds the trial deadline")
        threading.Event().wait(delay)
    start = time.time_ns()
    multiply = kernel(lambda: np.matmul(a, b, out=product), max(1, round(96 * scale)))
    transform = kernel(lambda: scipy.fft.rfft2(field), max(1, round(1024 * scale)))
    end = time.time_ns()
    return dict(readyNs=ready, startNs=start, endNs=end, matmul=multiply, fft=transform, imports=imports,
                numpy=np.__version__, scipy=scipy.__version__, pools=pools(),
                numpyBlas=blas(np), scipyBlas=blas(scipy))


def child():
    """Consume fixed JSON requests in one interpreter, preserving a deliberate leak."""
    np, _, imports = libraries()
    for line in sys.stdin:
        seed = json.loads(line)
        previous = os.environ.get("BENCH_LAST_SEED")
        os.environ["BENCH_LAST_SEED"] = str(seed)
        start = time.perf_counter()
        try:
            if seed < 0:
                raise ValueError("deliberate failure")
            a, b = np.random.default_rng(seed).random((2, 512, 512))
            for _ in range(16):
                value = float((a @ b)[0, 0])
            answer = {"value": value}
        except ValueError as error:
            answer = {"error": str(error)}
        answer.update(seed=seed, previous=previous, solveMs=(time.perf_counter() - start) * 1000,
                      entryNs=ENTRY_NS, imports=imports)
        print(json.dumps(answer, allow_nan=False), flush=True)


def process(seeds):
    # Stay in the runner's process group so cancelling a job also stops its numerical child.
    requests = "".join(json.dumps(seed) + "\n" for seed in seeds)
    command = [sys.executable, "-I", "-B", "-u", str(Path(__file__).resolve()), "--child"]
    started = time.perf_counter()
    launch = time.time_ns()
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as proc:
        try:
            stdout, _ = proc.communicate(requests, timeout=30)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)
    wall = (time.perf_counter() - started) * 1000
    rows = [json.loads(line) for line in stdout.splitlines()]
    if proc.returncode or [row["seed"] for row in rows] != seeds:
        raise RuntimeError(f"Unexpected worker response, exit {proc.returncode}: {stdout[:500]}")
    return dict(wallMs=wall, launchToScriptMs=(rows[0]["entryNs"] - launch) / 1e6, rows=rows)


def workers():
    os.environ.pop("BENCH_LAST_SEED", None)
    seeds = list(range(5))
    fresh = [process([seed]) for seed in seeds]
    reused = process(seeds)
    for single, warm in zip(fresh, reused["rows"]):
        row, = single["rows"]
        if row["previous"] is not None or row["value"] != warm["value"]:
            raise RuntimeError("The same seed differed between interpreters")
    failed = process([-1, 0])
    recycled = process([0])
    first, next_row = failed["rows"]
    if ("error" not in first or next_row["previous"] != "-1"
            or recycled["rows"][0]["previous"] is not None):
        raise RuntimeError("The failure or recycle check did not behave as expected")
    return dict(fresh=fresh, reused=reused, afterFailure=failed, recycled=recycled,
                freshTotalMs=sum(item["wallMs"] for item in fresh), reusedTotalMs=reused["wallMs"])


def main():
    params = json.loads(os.environ["COMSOLQ_PARAMS"])
    seed = int(params["seed_id"])
    if params["phase"] == "throughput":
        result = compute(seed, float(params["scale"]), int(params["start_at"]))
    elif params["phase"] == "worker":
        result = workers()
    elif params["phase"] == "transfer":
        payload = Path("payload.bin").read_bytes()
        Path("echo.bin").write_bytes(payload)
        result = dict(bytes=len(payload), sha256=hashlib.sha256(payload).hexdigest())
    else:
        raise ValueError(params)
    result.update(python=platform.python_version(), system=platform.system(), arch=platform.machine(),
                  entryNs=ENTRY_NS, seed=seed, limits={key: os.getenv(key) for key in LIMITS},
                  beforeWriteNs=time.time_ns())
    Path("result.json").write_text(json.dumps(result, allow_nan=False), encoding="utf-8")


if __name__ == "__main__":
    if sys.argv[1:] == ["--child"]:
        child()
    else:
        main()
