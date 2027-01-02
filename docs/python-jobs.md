# Architecture audit of Python and COMSOL jobs

The [general architecture](../ARCHITECTURE.md) has one queue writer. The new runtime fits
into that queue at submission, placement, launch and output checks. The
[client guide](agents/python.md) describes the commands. Paths below are relative to
[`backend/engine/src/`](../backend/engine/src/) unless linked elsewhere.

```text
external optimizers --> Python SDK --> comsolq --> queue engine (Queen)
       ^                                      /       |            \
       |                              local worker    |       SSH bridge
       |                                   |          |            |
       |                                   |        SQLite    helper (Drone)
       |                                   |          |            |
       +-- fetch after done <-- queue job folders <---+-- checked files
```

An optimizer owns its strategy, budget, candidate IDs, scientific checks and checkpoint.
The [SDK](../sdk/python/) starts CLI calls and streams events. The queue decides when and
where to run each candidate. Computers have no optimizer-specific thread pools. The
[example](../examples/async_optimization/) implements feedback in the client.

## Submission and identity

1. [CLI parsing](../backend/cli/src/queue/commands.rs) builds the same
   [Submit](../backend/shared/src/work.rs) for each runtime. A lowercase `.py` entry
   selects [PythonJob](../backend/shared/src/python.rs). It carries an environment
   name, required distributions, input names and output patterns. Python and COMSOL
   submissions stay separate. Multiple clients can submit both to the same queue.
2. `shared/preparation.rs` bounds the work before dispatch. Two workers take checks and
   transfers, with 128 waiting requests. The snapshot limit also covers copies in progress.
   A helper's `gateway/` captures local files and forwards them to the queue. The caller
   keeps files stable until it receives the reply.
3. `submission/batch.rs` expands files, CSV rows, sweeps and machine pairs. Each member
   keeps its own parameters. `submission/check.rs` reads the Python comment header,
   merges declarations and checks portable names. `submission/stage.rs` captures the
   entry file and declared originals. The Java compiler and MPH inspection stay on the
   COMSOL path. Python syntax, imports and calculations run on the assigned computer.
4. `submission/publish.rs` checks for duplicates after preparation and allocates J numbers
   in the queue transaction. The Python fingerprint includes declarations and environment
   name. Updating packages under the same name does not create a distinct input. Use a
   new environment name or request an intentional rerun for that comparison.
5. [Schema version 10](../backend/engine/database/README.md) adds nullable `job.python`,
   `attempt.cpu_seconds` and the `submission_receipt` table. The study kind alone cannot identify the runtime. Python
   uses the sweep kind and its script name occupies the existing `job_input.class` field.
   Older COMSOL records retain their job and attempt identities.
6. [Receipts](../backend/engine/src/submission/publish/receipt.rs) store the request
   signature and reply in the publication transaction, including all-duplicate replies.
   A matching project root and key recover the original IDs after a lost response even
   with `--again`. A changed payload fails. The key identifies one submit call. A
   `seed_id` parameter identifies a candidate. Experiment labels group comparisons.
   Use the J number for operations. An attempt is one execution under that number.

## Resource accounting

`runs/python.rs` probes locally configured interpreters in the background. The probe
reads distribution metadata without importing the numerical packages. `settings/python.rs`
and `bridge/` carry environment changes with computer reports. A new connection establishes
its own inventory. Losing the link invalidates the helper report. The worker resolves
the allowed local interpreter again before launch. Jobs cannot select a remote executable
path or trigger a package installation by declaring requirements.

- An online machine missing from `pythonEnvironments` is waiting for its first report.
  An empty array confirms that it has no environments. An offline machine loses its
  report. Submission and resource edits can accept a pending check on an online host.
  A single host must satisfy the requested cores, memory, environment and packages.
  A pinned job uses only its named machine. Auto can use any matching host. The planner
  waits for a matching report before launch. See `why` and `holds` for a pending job.
- `engine/planning.rs` builds a demand per job. Python bypasses COMSOL mesh sizing.
  It uses one core by default and estimates 1 GB for the first run. Later estimates
  use completed Python runs on the same machine with matching script, environment and task.
  Exclude startup-only samples below two CPU seconds. Across submissions, match every original
  path and hash before using other parameter trials. For one such trial allow twice its RAM peak,
  then use the highest peak plus 30%. Exact repeats use 30% even with one sample.
  Explicit bookings use the same resource
  checks as other jobs.
- `schedule/machine.rs` considers connection state, pauses, disk reserve, work outside the
  runner, active bookings and RAM pressure. A retry after a Windows allocation failure also checks Commit headroom. Python uses CPU
  slots only. When predicted durations tie, Auto prefers room for more Python jobs.
  Priority, cutoff and experiment conflicts still apply. Preview and forecast do not
  reserve resources.
- The [worker bootstrap](../backend/engine/src/runs/worker/python/bootstrap.py) sets
  `OPENBLAS_NUM_THREADS`, `GOTO_NUM_THREADS`, `MKL_NUM_THREADS`, `OMP_NUM_THREADS`,
  `OMP_THREAD_LIMIT`, `VECLIB_MAXIMUM_THREADS`, `NUMEXPR_NUM_THREADS`,
  `NUMEXPR_MAX_THREADS` and `BLIS_NUM_THREADS` before loading site hooks and user code.
  These variables guide libraries that honor them. Scripts can override them, start
  additional pools or call other libraries. They provide no universal CPU quota.
- `script.log` records the interpreter, platform, declared package versions and assigned
  cores. The final Python row in `logs/usage.csv` adds `cpu_seconds`, `peak_memory_mb`
  and `peak_reserved_mb` when available. `show` and `history` report the displayed
  attempt's CPU seconds, peak RAM and peak Windows Commit. The CSV columns `reserved_mb` and
  `peak_reserved_mb` mean private Commit in MiB. Missing readings are unavailable. The exit counters cover short scripts that finish
  between samples. Windows reads the job's total CPU time and peak commit, plus the
  interpreter's peak working set. Unix reads the child's CPU time and maximum resident
  memory at exit. The worker also keeps higher memory peaks seen in live group samples.
  A short peak across several child processes can still fall between samples. If recovery
  loses access to the exit counters, CPU seconds remain unknown.

## Launch, link loss and return

`execution/launch.rs` stores the attempt and control identity before launch and builds the
worker specification. The local worker and a helper consume the same specification. The
[Python launcher](../backend/engine/src/runs/worker/python/mod.rs) starts a fresh interpreter
in its own working folder. It delays site initialization, makes staged modules importable
and runs the entry point as `__main__`. It combines stdout and stderr. This isolates
interpreter state across jobs. The worker account still needs to trust submitted code.

```text
Queen         worker.prepare -> upload if needed -> worker.read -> ... -> worker.read
helper        validate order   verify inputs       launch        journal   offer outputs
Queen         <- replay from last saved sequence <- pull, install, verify -> commit -> ack
```

1. `bridge/transport.rs` starts the SSH bridge. `relay/wire.rs` checks protocol and
   program compatibility. Each attempt owns an independent SSH connection for the whole run,
   including uploads and downloads. The helper forwards commands and reports its environments
   over a separate management connection. It journals attempts while the queue owns the database.
   Update the CLI, engine, helper and windows together.
2. `runs/worker/remote/files.rs` restricts Python input transfers to the script and
   declared files. `runs/transfer/` checks portable paths, byte counts and SHA-256.
   The helper can privately copy an identical, verified input set from a still-present
   attempt in the same batch. Otherwise it requests an upload. There is no permanent
   dependency cache. Installed packages stay on their own computer.
3. The first read authorizes launch. `runs/worker/remote/client.rs` tracks the control
   serial, process identity and ordered journal. `execution/remote.rs` commits the
   sequence with its changes. A disconnect after possible launch leaves the booking in
   place. Reconnection follows the same attempt. Repeated records do not repeat writes.
   The helper journal cursor is separate from a client's watch cursor.
4. `runs/logs.rs` reads optional Python progress. A normal return leaves a completion
   marker for recovery when exit status is lost. `runs/worker/collect.rs` checks the
   declared files after success. Incomplete calculations cannot count as successful
   results. A running Python stop terminates the process group. Pausing controls future
   starts. A replacement starts from the beginning under a new J number.
5. Before accepting the final event the queue downloads the offered files to staging,
   installs them and verifies the final set. A blocked return retries. The queue keeps
   the pending acknowledgement in `run_control` after commit. The helper checks the
   acknowledged bytes before removing files. Never delete an unconfirmed run to
   force a retry.

## Reading results and keeping history

| Client need | Existing path and limits |
|---|---|
| React to individual results | [watch](agents/cli-api.md#watch) emits rows per J number, including batch members. One line can carry several changes. Apply snapshots and updates, checkpoint the cursor, and handle repeated delivery. |
| Recover a gap | `queue/watch.rs` retains 4,096 events across projects. `queue/read.rs` selects whole submissions for active jobs and the 60 most recent ends. A large batch can expand that view. Reconcile outstanding IDs with [show](agents/cli-api.md#history-and-show) even if absent from a snapshot. |
| Check a chosen set | [wait](agents/cli-api.md#wait-and-inbox) reports completion or an intermediate condition. [progress](agents/cli-api.md#progress-and-eta) summarizes the queue, project or batch. Neither provides a resumable stream of member IDs. |
| Copy one result now | [fetch](agents/commands.md#fetch) accepts the finished member's J number. The queue records fetched files after successful delivery. Retrying identical copies is safe. A replacement can change the resolved ID. |
| Inspect from a window | `backend/pages` supplies runtime, parameters, progress, machine, usage, files, errors and applicable controls to the existing views. Live readings can precede committed events. Consume results only after the queue reports `done`. |

The queue computer keeps the original submission and returned files in its configured jobs
folder. A Windows queue therefore holds results from both Windows and Mac. Existing computer
paths remain in effect. The helper uses its own configured working directory. `execution/manifest.rs`
publishes `job.json` from SQLite with job settings, attempts, file hashes and states. A delayed
manifest write can be retried. Read current status through the CLI.

`files/fetch.rs` supplies batch tables and experiment metadata. `files/clean.rs` and its
recovery journal retain the existing preview, unfetched-result protection and undo rules.
Cleaning can remove bytes while the job history remains. Save scientific inputs, outputs,
environment evidence and optimizer state in the project archive before cleanup.

## Short jobs and scaling

One job pays for its own interpreter start, imports, checks and result collection. A CSV
batch shares submission overhead while preserving independent execution and results.
Measure submission, queue delay, interpreter and import time, transfer, database work and
end-to-end throughput separately. Include live and historical view costs with large
batches. A persistent worker would need an explicit reset contract for modules, native
library state, files, memory and cancellation, plus a crash boundary for each candidate.
The current launch path keeps a process boundary per attempt.

See the [two-host measurements](python-performance.md) for throughput, memory,
thread use, interpreter reuse and the cost of viewing long histories. Use the
[verification guide](../tools/python_jobs/README.md) to repeat the checks.
