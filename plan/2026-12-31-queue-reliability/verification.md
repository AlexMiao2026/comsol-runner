# Queue reliability verification

31 December 2026 · [Plan](plan.md) · [Testing guide](../../docs/testing.md) · Base `9547b9f`

The five path previews selected T2, T3, T3, T2 and T1 in order. The combined selection with
`--node release` used host regression for the overlapping checks. There were no unmapped or manual
paths. Each engine scenario used a private queue, kept across its own restarts. All workers and
helpers used stand-ins or replay. No solver, production queue or installation was involved.

## What changed

| Phase | Reproduction and checks |
|---|---|
| 1 · Helper | Refusing the control write with the connection open produced an end while the child was alive. Replay now keeps the worker, booking, cursor and pending stop until confirmation. It records one end. Reconnect, a lost receipt and an ordinary finish also passed. |
| 1 · Windows | Empty and partial journals failed to parse. Mismatched identities and completion during restart already behaved safely. Six Windows cases cover those four paths, a missing job object and a failed stop. Repair requires membership, creation time and agreement with the saved bytes. |
| 2 · Clean and undo | The original code left 16 wrong file locations across two opens after interruptions. The post-commit controls already passed. Both directions now pass at the link, first move, last move and commit boundaries. Tests check both names, contents, deadline, unrelated files and conflict recovery. |
| 3 · Edits | The design, both client contracts, page actions and CLI cover guarded edits. A change from four cores to eight survives a stale request for two. A fresh request succeeds. Starting, replacing or changing one selected run rejects the group. Clock updates still allow the edit. |
| 4 · Holds | Reversing the computer order keeps the summary, per-computer reasons and watch output stable. Tests cover fixed targets, unknown offline capacity, memory, GPU limits, contention and CPU fallback. |
| 5 · Forecast | On eight cores, C runs from 10 to 160 seconds and B from 160 to 180. With a 90-second C, B runs from 100 to 120. Forecast and dispatch agree. Tests include shared capacity across projects, paused work, unknown ends, offline computers and an unchanged input queue. |

## Reproduction runs

| Case | Run | Elapsed |
|---|---|---:|
| Refused stop, reproduced | `run-8e91560e67224d73b446d40c85b75a0f` | 0.799 s |
| Windows startup, reproduced | `run-7f77bc2486724d53a70097ab0730077b` | 83.593 s |
| Interrupted moves, reproduced | `run-ae1e9b72601b4b59979a111242126e8e` | 7.772 s |

## Combined checks and reuse

| Check | Run | Elapsed | Result |
|---|---|---:|---|
| Design sample engine | `run-d1bf7339be884259a0918be0e4993b3e` | 0.065 s | Passed stale and fresh edits and offline details. |
| Guarded CLI with replay | `run-193109dab24346c49c12966fcc64a516` | 0.685 s | Stale request exited with code 2 and reported eight cores. Fresh edit set two. |
| Mac host regression | `run-b1b409df582f4d09b2f6454a73ed1632` | 233.687 s | Four steps failed. Reused passing checks including the Mac build, live pages, refused stop, lost receipt, jobs, bridge and database. See corrections below. |
| Mac formatting | `run-1edeb23ea88949d18f8bec2b4a3403b5` | 0.337 s | Passed after formatting request variants. |
| Mac workspace lints | `run-f9b8c69f4fb349deb7ee6c9658539e10` | 10.848 s | Passed after removing redundant clones. |
| Mac GPU preview replay | `run-a98bc0b2d8aa409c898dd408f9c3d360` | 3.099 s | Passed after distinguishing zero capacity from a busy GPU. |
| Mac focused checks | `run-87c9524f15cd45ee9d6584dc4ccdda54` | 17.908 s | Passed after restoring the single-link diagnostic. Files, operations, pages, schedule, shared, integration and window had 203 passes and three ignored cases. |
| Windows worker follow-up | `run-63391b503d2347fa91ba864e9c0ba167` | 6.293 s | 48 passed, including the six startup cases. Twelve ignored cases include child entry points and separate replay checks. |
| Windows host regression | `run-621c23ed723b42fd95470a4e84792315` | 219.657 s | All 24 steps passed, including six native contract tests, Vite, 21 replay tests, live pages, six job and six bridge scenarios and the database. |

The Windows worker follow-up separated the failed-stop fixture from identity recovery and checked
the start event explicitly after `run-7f92daeae52d4950a02cb9b6a40102f3` (71.554 s) failed.
The first Windows host run, `run-add4450b26cf48b8b5f61847384e596a`, lost its output during replay
and has no final duration. The complete Windows run above replaced it. Both hosts passed the
12,000-job database checks including interrupted writes and cleanup undo.

## Forecast cost

One warm-up and 15 timed calls per shape, each with 10,000 jobs on the same Mac in the default
Rust test profile. The [benchmark](../../backend/engine/src/schedule/tests/dispatch.rs) checks
that every job receives a finish time. Times in the table are milliseconds per forecast.

| Requests | Original median | Original max | New median | New max |
|---|---:|---:|---:|---:|
| Uniform | 13.28 | 13.98 | 18.24 | 21.09 |
| Mixed | 16.97 | 18.51 | 34.93 | 35.81 |
| Distinct memory estimates | — | — | 33.41 | 34.09 |

The baseline with the benchmark added was `run-a38752f2c3f74180ba953087255b074e` (2.750 s).
The new run was `run-dca157ae7b66430d990e5f9ff941ff78` (1.873 s). The distinct-memory case
was added after the baseline. Median time rose by 4.96 ms for uniform requests and 17.96 ms
for mixed requests. The extra work buys the early opening in the eight-core example.
[Progress](../../backend/engine/src/queue/progress.rs) only calculates the forecast when an ETA
is requested. These measurements cover forecast calls in a test build, not end-to-end latency.

## Limits and rollback

- The forecast groups equivalent requests and limits failed searches to 32 times the waiting
  count across a projection. If it exhausts that budget, remaining jobs have no estimate.
  The live scheduler has no such limit.
- Keep uncertain attempts booked until reconciled. Repair helper storage before reopening a
  journal after a failed event write. Preserve a conflicting move record and both files until
  ownership can be verified. Resolve pending moves before removing the recovery reader.
- A rejected guarded change needs a fresh review. Never resubmit it as a plain edit automatically.
- Native builds and contract checks do not cover a visual desktop review. Live and remote solves
  were outside this plan.
