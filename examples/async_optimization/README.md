# Asynchronous heat optimization

Move a conductive patch to minimize the peak temperature of a square plate.
The client chooses points. Each Python job evaluates one point and exits.

```text
compass ----+
anneal -----+--> pending seeds --> queue --> fem.py --> result.json
optimistic -+        ^                                      |
                     +---- update only the owning search <--+
```

## Run

Use Python 3.9 or newer for the client. Put `comsolq` on the command path or
pass `--executable PATH`. Check `comsolq python --json` for an available
[worker environment](../../docs/agents/cli-api.md#python-environments).
The script uses the standard library. No COMSOL installation is needed for
the calculation. The queue may choose any eligible worker. Use `--machine ID`
to select one and `--environment NAME` to change the default interpreter.

From the repository root in PowerShell:

```powershell
$env:PYTHONPATH = "sdk/python"
py -3 examples/async_optimization/optimize.py --state private/fan-noise --budget 8 --inflight 3
```

On macOS:

```sh
PYTHONPATH=sdk/python python3 examples/async_optimization/optimize.py --state private/fan-noise --budget 8 --inflight 3
```

These commands submit up to **24 jobs**, eight per search. The client prints
each seed and J number, then the best measured point for each search.
For a single search add `--strategy compass`, `--strategy anneal` or
`--strategy optimistic`. To run three separate clients, give each its own
state folder and strategy. Each client then has its own budget and limit.

## How the client advances

- **Compass** tries four axis directions around its best point and halves the
  step after each cycle.
- **Anneal** proposes Gaussian steps around the last accepted point. Lower
  temperatures win. The chance of accepting an increase falls as the search
  progresses.
- **Optimistic** scores 128 random points using all its measured values and
  their distances. Its slope of 0.1 is a search heuristic.

Each search has at most one outstanding evaluation. The client fills up to
`--inflight` slots (1 to 3) and listens for the first completion through
[the SDK](../../sdk/python/README.md). A free slot goes to the next ready
search. A slow job cannot delay an unrelated search when a slot is free.
Each search stops after its own budget. These short searches demonstrate
feedback and scheduling and give no guarantee of a global minimum.

## Restart

Use one writer per state folder. Run the same command again from the same
project folder on the same queue. Keep the scripts and settings unchanged.
The client writes and flushes `checkpoint.json` through a temporary file
before submitting each proposal. Every seed has a run ID, strategy and
sequence number. The seed also serves as the submission request ID.

After a lost reply the client repeats the same request to recover its J number.
It resumes known jobs by ID and accepts a replacement only for the same seed.
Single results go to `<state>/<seed_id>/result.json`. A replacement in a batch
has a member folder, for example `<state>/<seed_id>/J3.1/result.json`. The checkpoint records
the measured value and releases the slot together. Completed searches print
their saved answers without submitting new work. Use a new folder for a new run.

A failed or stopped evaluation, a bad result or a timeout stops the client and
leaves pending work in the queue. Inspect `comsolq show JOB --log` and resolve
the failure before resuming. The default wait for the next completion is 300
seconds. Adjust `--timeout` for a busy queue.

## Calculation

`fem.py` solves `-div(k grad T) = q` on the unit square with zero temperature
on all four edges. A fixed Gaussian heat source is centered at (0.35, 0.65).
The patch raises conductivity from a background of 1 to a peak of 4 at
(x, y). All quantities are dimensionless.

The 20 by 20 grid has 800 linear triangles and 361 interior degrees of freedom.
The script evaluates conductivity and load at each triangle centroid, then
solves the assembled equations by diagonally preconditioned conjugate gradients.
It reports the highest nodal temperature as `value` and checks the largest
absolute entry of the recomputed residual against 1e-10. For direct jobs,
supply `seed_id`, `x`, `y` and optionally `n` (2 to 128 cells per side).
