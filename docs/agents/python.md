# Python jobs

Use the same `comsolq` queue as COMSOL. A script runs once in its own working folder on one
computer. A long-lived client can send more work while earlier jobs run. The
[Python SDK](../../sdk/python/) wraps the commands. The
[optimization example](../../examples/async_optimization/) keeps three strategies running
and checkpoints their state outside the queue.

## First job

Run `comsolq machine` and `comsolq python` from your project. Check which computers are
online and have a working `default` environment. If needed, ask the owner to
[register an environment](#environment-setup). Run only trusted scripts and modules.
The script has the worker account's access to files and services.

Save this as `solve.py` in the project.

```python
#RUN out result.json
import json
import os
from pathlib import Path

params = json.loads(os.environ["COMSOLQ_PARAMS"])
x = float(params["x"])
print("COMSOLQ_PROGRESS 50 Computing score", flush=True)
result = {"seed_id": params["seed_id"], "score": (x - 0.25) ** 2}
Path("result.json").write_text(json.dumps(result, allow_nan=False), encoding="utf-8")
```

```text
comsolq submit solve.py seed_id=S001 x=0.6 --cores 1 --memory 1 --machine auto --project fan-noise --request-id fan-A-001 --json
comsolq show J141 --json
comsolq wait J141 --for 2m --json
comsolq fetch J141 --to results/S001 --json
```

Replace `J141` with the returned run ID. Submit returns after the queue accepts the job.
If `wait` returns code 4, the job can still be running. Fetch after `state` becomes `done`.
For a single run the result is `results/S001/result.json`. Validate the returned ID and score
before using either. A repeat fetch accepts identical files and refuses conflicting files
unless you explicitly choose `--replace`.

## Inputs and outputs

- Choose a registered name with `--python science`. Use `--requires numpy,scipy,shapely,scikit-image`
  to require installed distributions. Leave this option out for standard library code.
- Place modules and data beside the script. Add `--input geometry.py --input mesh.npz` and
  import `geometry` normally. JSON, CSV, NPY, NPZ and WKB are regular files. Use portable,
  distinct file names without folders. Treat case and Unicode spelling variants as the same
  name. Send large arrays as files. Read staged inputs from the working directory.
- Use `--output result.json --output "field*.npy"` to declare results. Each pattern must match
  at least one new, nonempty regular file in the working folder. The runner checks the files.
  The client checks their meaning, including dimensions, finite values and numerical tolerances.
- The following header can replace those flags. Put it before the first code line.
  Command options and header declarations are combined.

```python
#RUN in geometry.py mesh.npz
#RUN requires numpy,scipy,shapely,scikit-image
#RUN out result.json field*.npy
```

- `COMSOLQ_PARAMS` is a JSON object with **string** values. Convert numbers explicitly.
  Use `seed_id` as an ordinary parameter, preserving leading zeros. `COMSOLQ_CORES`
  gives the assigned core count. Avoid secrets in parameters, logs and result files.
- Print optional progress as `COMSOLQ_PROGRESS N description` with a whole percentage
  from 0 to 100. Flush the line. The runner reserves 100% for checked results. Return normally
  or exit with status zero. Leave out COMSOL markers. Python jobs are CPU only and do
  not support study selection, mesh measurement or model retention.

## Batch and continuous use

For one job per candidate, save this table as `seeds.csv`.

```csv
seed_id,x
S002,0.4
S003,0.5
```

```text
comsolq submit solve.py --runs seeds.csv --project fan-noise --request-id fan-A-002-003 --json
comsolq watch --project fan-noise --reconnect --json
```

Use the IDs in both `data.jobs` and `data.duplicates`. If `J142.2` finishes first, a client
can immediately call `comsolq fetch J142.2 --to results --json` and read
`results/J142.2/result.json`. The other member can still be running. A fixed parameter
plus `--each` makes a sweep. Multiple `--each` options form all combinations. Use CSV for
paired values. Keep one batch within 10,000 runs.

For several producers, give each a separate checkpoint and a unique request key prefix.
Keep these identities separate.

| Identity | Use |
|---|---|
| `--request-id fan-A-002-003` | One submission, including a whole batch. Save the key and unchanged request before sending it. [Retry the identical request](cli-api.md#submit-and-again) after a lost reply. |
| `seed_id=S002` | A candidate chosen by the caller. Use `show` to read `data.jobs[].params.seed_id` even when the work was a duplicate. |
| `--experiment FN8.2.1` | Optional [registered experiment](commands.md#project) for comparisons such as a run on each computer. |
| `J142.1` | The individual run to query, fetch or stop. Store new IDs when using `again`. |

1. Limit outstanding work per producer. Count submissions without a reply against the limit.
   If checks or transfers are full, back off and retry with the saved key. Never change keys
   just to retry a timeout.
2. Apply every `jobs[]` entry in a watch line. Match only your IDs. Save the cursor together
   with state and pending result work. A snapshot replaces the live map. Keep your outstanding
   IDs separately because older completions can leave that map.
3. Resume with `--after CURSOR` on the same queue and project. On startup, a reset or a missing
   member, reconcile outstanding IDs with `show`. A `removed` entry alone says nothing about
   success. See [replay limits](cli-api.md#reconnect-and-replay).
4. Fetch each successful member, verify the result and record its use before generating the
   next candidate. Make this step safe to repeat after a crash. Record failures and stops
   too, so no lost slot can stall the optimizer. Stop producing when the budget is reached.

## Environment setup

The owner chooses local interpreters in `python.json` in each engine's home
(`~/.comsol-runner` or `COMSOLQ_HOME`). Save a UTF-8 JSON object like this Windows example.

```json
{"science": "D:/envs/science/Scripts/python.exe"}
```

On macOS the same name can select a separate native ARM64 installation.

```json
{"science": "/opt/envs/science/bin/python3"}
```

Use existing, verified absolute paths on each computer. Create and maintain each environment
locally with the appropriate native packages. Do not transfer a virtual environment. The
runner installs nothing. It checks distribution metadata with Python 3.8 or newer in isolated
mode. User site packages and `PYTHONPATH` are excluded. Run a representative calculation
on each target to catch missing native libraries and numerical differences.

- With no file, the runner looks for a default Python 3 interpreter (`python.exe` or the
  Windows launcher, or `python3` on Mac). A file replaces discovery. Include a `default`
  entry to keep that name available. An empty object disables Python.
- Use up to 16 names. Start and end each with an ASCII letter or digit. The middle can
  also contain `.`, `-` and `_`. Environment names match exactly. Distribution names
  ignore case and normalize consecutive separators to a single hyphen.
- Check `comsolq python --json` after changes. Registry checks are spaced at least five
  seconds apart. A package change at the same path may take five minutes to appear.
  Use different environment names to distinguish pinned versions. `--requires` checks
  presence by name only. The run log records versions of declared distributions.
- Use `retries=0` to disable retries or `retries=2` for up to two retries with the SDK methods
  `submit`, `submit_batch` and `retry`. The queue starts with one retry by default. Make sure any
  external side effects are safe to repeat.
- `--machine auto` lets the queue choose among eligible computers. Pin one by its name
  from `comsolq machine` or specify `--cores 2 --memory 3 --priority medium` to request
  resources on any eligible computer. Memory is in GB. With no estimate, start with
  one core and 1 GB. Request enough for the input and temporary arrays.
- The worker sets numerical library thread variables before loading your code. Keep
  explicit pools and child processes within the same allocation. See the
  [limits of these settings](../python-jobs.md#resource-accounting).

## Troubleshooting

| Symptom | What to check |
|---|---|
| Submission refused or job waiting | Compare `comsolq python --json` with the requested name and distributions. Check `show ID --json` for `why` and `holds`. Check the helper link and machine limits. |
| Import, parameter or runtime error | Use `show ID --log` and `fetch ID logs --to diagnostics/ID`. Read the combined stdout and stderr in `script.log`. Check `COMSOLQ_RUNTIME`, the traceback and spelling of staged modules. |
| Memory allocation failed | An uncaught `MemoryError` or SuperLU allocation error can retry from the start within the [job retry limit](commands.md#retries). On Windows the queue uses the observed Commit peak and reports the last job limit when available. Check `script.log` and reduce concurrent work or the problem size if it fails again. |
| Process finished but no usable result | Compare the names written with each output pattern. Check for empty files and transfer errors. Only consume `done` results. Leave unconfirmed helper files in place. |
| Need to defer work | Use `pause ID` and `resume ID` for waiting jobs. Neither suspends running Python on Windows or Mac. |
| Need to cancel or retry | `stop ID` terminates running Python. Check the final state. `again ID` reruns saved inputs from the start with a new J number. For code or input changes make a new submission. |
| Need to retain evidence | Fetch results, logs and originals before [cleaning](commands.md#clean). Keep your own archive. `files` shows what remains in the job folder. |
