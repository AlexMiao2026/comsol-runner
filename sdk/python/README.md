# Python client

Use Python 3.9 or later and a matching `comsolq` on the caller's computer. The client
uses only the standard library at runtime. From the repository root, put
`sdk/python` on `PYTHONPATH` or install the local package with
`python -m pip install ./sdk/python`. The job script itself needs no client library.

```text
Python caller -> comsolq --json -> local engine or helper -> Queen
Python caller <- watch --reconnect --json <- committed changes
Python caller <- fetch ID --to DIR <- checked output files
```

## Submit and collect

Save this as `sample.py` in a project folder. Each evaluation gets its own working
directory. Parameters are strings. Declare any input files and result patterns
when submitting the work.

```python
import json
import os
from pathlib import Path

params = json.loads(os.environ["COMSOLQ_PARAMS"])
print("COMSOLQ_PROGRESS 25 Reading parameters", flush=True)
result = {"seed_id": params["seed_id"], "value": float(params["x"]) ** 2}
Path("result.json").write_text(json.dumps(result), encoding="utf-8")
```

Run the caller from that folder. This submits real work to eligible computers.
Use `dry_run=True` for a preview and skip collection in that case.

```python
from contextlib import closing
from pathlib import Path
from comsol_runner import Runner

runner = Runner()
print(runner.environments())
batch = runner.submit_batch(
    "sample.py", [{"seed_id": "a", "x": 2}, {"seed_id": "b", "x": 3}],
    request_id="sample-round-1", outputs=["result.json"], cores=1,
)
targets = [batch["id"]] if batch["id"] else batch["duplicates"]
if batch["jobs"]:
    targets += batch["duplicates"]
with closing(runner.completed(targets, timeout=300)) as finished:
    for row in finished:
        key = row["id"]
        if row["state"] != "done":
            print(runner.query(key, log=True))
            continue
        destination = Path("results") / row["params"]["seed_id"]
        report = runner.fetch(key, destination)
        if report["code"]:
            raise RuntimeError(report["notes"])
        folder = destination / key if "." in key else destination
        print(key, (folder / "result.json").read_text(encoding="utf-8"))
```

For one job use `runner.submit("sample.py", {"seed_id": "c", "x": 4},
outputs=["result.json"], request_id="sample-round-2")`. A batch takes up to
10,000 mappings with the same keys. It uses a temporary UTF-8 CSV, closed before
submission and removed after the call. Values are converted to text. File names
in `inputs` are relative to the script. The runner never installs packages.

Both calls return the submission report's `data`. Keep `id` for the new submission,
`jobs` for its new member IDs and `duplicates` for any existing matches. An
all-duplicate reply can have a null `id` when matches span several submissions.
When all matches cover a single batch, its `id` selects that entire batch.
Use that ID to keep command lines short. Options include `name`, `project`, `machine`, `cores`,
`memory` in GB, `priority`, `environment` (default `default`), `requires`, `inputs`,
`outputs`, `request_id`, `force` and `dry_run`.

## Recovery and independent callers

- Save a unique `request_id` with the intended submission **before** sending it.
  Choose 1 to 128 UTF-8 bytes without whitespace or control characters. If a reply
  is lost, send the identical submission from the same project root with the same
  ID. Queen returns the first report. A changed request conflicts. `force=True`
  requests another run of completed work and still honors the request ID. The
  queue can reuse an active match. A preview does not reserve an ID. `seed_id`
  is an ordinary script parameter.
- `completed(job, cursor=None, timeout=None)` yields each terminal member once per
  call, including `failed` and `stopped`. It queries history on entry, on replacement
  snapshots and when a pending ID leaves the live list. It checks replayed
  stops against history in case the stop was undone. Use `id`, `state` and
  `params` on each row. Query for full details. Save processed IDs with your
  results across restarts. Previously completed jobs can be delivered again.
- `watch(job=None, cursor=None, timeout=None)` yields the CLI's
  [JSON events](../../docs/agents/cli-api.md#watch). A selection filters `jobs`
  and `removed` by exact ID or batch, while `progress` remains queue-wide.
  Replace the live map on a snapshot and apply updates in order. Commit the
  map and opaque `cursor` together after processing the whole event. Reuse the
  cursor only on the same queue and selection. On `reset="cursorUnavailable"`,
  reconcile pending IDs with `query`. Intermediate changes may have expired.
- Each iterator owns its CLI process and reads on demand. A slow consumer applies
  backpressure through its pipe. The reconnecting CLI replays retained changes.
  Use `contextlib.closing` when breaking early. A stream timeout limits the whole
  subscription. Closing it leaves jobs running. Bound outstanding submissions
  in the caller, as in the [optimization example](../../examples/async_optimization/optimize.py).

## Other calls

`Runner(executable="comsolq", cwd=None, env=None, timeout=60)` accepts a path to
the command, a project folder, overrides for the child environment and a command
timeout in seconds. Options after the executable are keyword-only. Pass a single
J number, batch ID or nonempty list of them wherever a job is required.

`query` and `completed` split long ID lists into bounded `show` commands. Each
history read shares a deadline across its commands and returns each resolved
ID once. The queue can change between reads. `wait` can consume notices, and
`fetch`, `cancel` and `retry` can change files or jobs. Each uses one command.
If that command exceeds the Windows limit, the SDK raises `ValueError` before
launch. Use a batch ID or explicitly select smaller groups. For large selections
across batches, `completed` can track all members through one subscription.

| Call | Returns or changes |
|---|---|
| `machines()`, `environments()`, `queue()` | Machine records, environments by machine ID, or the current `list` object. |
| `query(job, log=False)` | Detailed job records, including older runs. |
| `wait(job, timeout=1500)` | One report with `jobs`, `messages`, `pending` and `code`. Use zero for an immediate check. A notice can end the wait early. |
| `fetch(job, to, only=None, replace=False)` | Copied files, notes, byte count and code. The default kind is results. Use separate destinations for concurrent copies. |
| `cancel(job, note=None)` | Requests a stop. Check final status separately. |
| `retry(job, machine=None, cores=None, memory=None, priority=None)` | Runs saved inputs again and returns the new submission. This can stop a selected active job. |

Check [exit codes](../../docs/agents/cli-api.md#responses-and-exit-codes) on
`wait` and `fetch`. Code 1 indicates failure, 3 a stop and 4 unfinished work or
an intermediate result. Wait code 6 needs attention. CLI refusals raise
`RunnerError` with `code` and `response` when available. A missing executable
raises `OSError`. A command or stream deadline raises `TimeoutError`. A timeout
can leave accepted work running.

The offline checks in `tests/` use mock CLI replies and need no engine. See the
[testing guide](../../docs/testing.md) for project test selection.
