# Queue reliability plan

31 December 2026 · Proposed only · Reviewed at `b6b0583` · [Roadmap](../roadmap.md) · [Testing](../../docs/testing.md)

**Goal.** Keep track of work that may still be running, protect files and edits, and tell the owner and agents why a job waits and when it may finish. These changes serve existing [requirements](../requirements.md) for scheduling, stopping jobs, recovery, editing and file management.

**What to borrow from Builder.** Keep an unconfirmed remote result open, check a change against the version the user saw, and keep the reason for a resource hold as data. Keep the runner's single queue, database, choice of computers, memory protection and five pages. Leave the decision about which jobs to run in the engine.

```text
worker -> numbered event -> queue transaction -> confirmed end -> release resources
    |                             ^
    +-> control failed -> check the same attempt again

window or command -> selected jobs + expected state -> engine checks -> change or conflict
queue state -> shared scheduling decisions -> starts / wait reasons / finish estimates
```

The first two phases address possible crash or I/O failures identified in source review. Reproduce each with a stand-in before choosing the fix. Record any case the current code already handles. Phases 3 and 4 can proceed independently after the recovery rules are clear. Phase 5 uses the same scheduling decisions as phase 4. The numbers below are local phases. The requirement numbers in the original roadmap keep their meaning.

## 1. Confirm the end of an attempt before releasing it

**Remote control failure.** The [helper](../../backend/engine/src/runs/worker/remote/server.rs) saves controls before sending them to an active worker. A failed write can return a refusal. The [client](../../backend/engine/src/runs/worker/remote/client.rs) treats some refusals as terminal. The [worker controller](../../backend/engine/src/execution/mod.rs) can turn the error into a local end. An ordinary stop can then be [reported as stopped](../../backend/engine/src/execution/retry.rs) and lose its [control record](../../backend/engine/src/execution/events.rs). A dropped connection already has a separate retry path.

1. Distinguish a proven failure before launch, a control or observation failure after possible launch, and a confirmed worker end. Keep the attempt, group, committed cursor, stop request and resource booking when the outcome is unknown. Report that the stop needs confirmation. Reconcile the same worker on reconnect. Preserve the existing event and receipt checks.
2. If identity cannot be confirmed, keep the reason available to the owner. Avoid a tight retry loop. A refused command alone cannot release a GPU, start a replacement or send an end message.

**Windows startup.** The [queue](../../backend/engine/src/execution/launch.rs) records the group first. The [worker](../../backend/engine/src/runs/worker/mod.rs) creates a journal, starts the process and then writes its identity. The [Windows child](../../backend/engine/src/runs/windows.rs) can outlive the parent. A crash in this interval may leave an empty or incomplete journal.

3. Reproduce the gap with a stand-in child. Use the saved group to check a surviving process and validate its membership and creation time before taking control. If that cannot be done safely, keep the result unconfirmed. Never act on a PID alone. Keep the existing behavior when a worker completed during restart.

**Acceptance.** Extend the [helper replay cases](../../backend/engine/src/execution/remote_tests.rs) to fail a control write after launch while the link stays open. Check the worker is still live, the queue still owns its booking, and only one end is recorded after recovery. In a separate [Windows worker case](../../backend/engine/src/runs/worker/tests.rs), interrupt between process creation and identity persistence. Check empty, partial and mismatched identities. No second launch, false stop or unrelated termination is allowed. Cover a normal end and a lost acknowledgement as controls.

**Rollback.** Keep uncertain attempts available for inspection and block their automatic restart. Restore the previous transport only after pending attempts have been reconciled. Treat the Windows and helper fixes as separate changes.

## 2. Recover an interrupted clean or undo

The [cleaning manifest](../../backend/engine/src/files/clean.rs) is written inside a [transaction](../../backend/engine/src/files/work.rs) that commits after the moves. The [move guard](../../backend/engine/src/files/paths.rs) rolls back ordinary errors. Forced process exit can leave files in the trash without a committed record. Result collection already uses a [saved record of file identities](../../backend/engine/src/runs/worker/recovery.rs).

1. Save a durable intent before the first move. Record a unique operation ID, direction, exact paths inside the job folder, file identities and the expected database state. Use the same recovery rules for cleaning and restoring. Keep the ten-minute undo period, preview validation and protections for unfinished or unfetched work.
2. On restart, reconcile each pending operation with its committed event. Check both ends of a move. A hard link may have been made before the old name was removed. If identity or ownership changed, leave the files alone and report the conflict. Never clear a directory to resolve ambiguity.

**Acceptance.** Extend the [undo cases](../../backend/engine/src/files/work_tests/undo.rs). Stop the test process after linking, after the first and last moves, and after commit before the reply. Repeat for undo. Restart twice. Check the database, the exact contents at both paths, the undo deadline and unrelated files. A replaced destination must survive. Keep the existing normal error and expiry cases.

**Rollback.** Resolve or retain a readable copy of every pending intent before removing its reader. Disable affected moves if recovery is uncertain. Preserve the original files and committed history.

## 3. Reject stale edits from a window or agent

[Move and undo](../../backend/engine/src/operations/edit.rs) already check what changed. A plain [Set request](../../backend/shared/src/work.rs) carries the job IDs and new values. Two operators can overwrite the same field, or a job can be replaced between display and submission. A single database writer alone cannot identify a stale edit.

1. Capture the exact selected IDs and expected edit state from the view that opened the editor. Keep it through the [page intent](../../backend/pages/src/queue/mod.rs) and [request](../../backend/pages/src/queue/actions.rs). Do not create the expected state from a newer queue snapshot when the click arrives. Routine clock and usage updates must not invalidate an edit.
2. Check the requested fields, eligibility and identity inside the write transaction. Reject a stale group together and return the current conflicting value or replacement ID. Let an agent request the same check. Preserve the documented behavior of [commands](../../docs/agents/commands.md) that intentionally follow replacements. Keep stop and explicit rerun protections.
3. Both windows display the conflict supplied by Rust and let the user review the current value. Keep selection, keyboard access and existing undo behavior. Update the command reference and both client contracts together.

**Acceptance.** Start at 4 cores. An agent changes the value to 8. A window still showing 4 requests 2. The engine must preserve 8 and report the conflict. Retry from a fresh view and accept 2 if still eligible. Cover an intervening start, a replacement, one stale row in a group and an unrelated clock update. Extend [page editing](../../backend/pages/src/queue/tests/editing.rs) and [replacement tests](../../backend/engine/src/operations/tests/replacements.rs).

**Rollback.** Keep the existing safe move, stop and undo rules. A guarded edit that cannot be checked must fail clearly. Never retry it automatically as an unguarded edit.

## 4. Explain why no computer can start a job

The [scheduler](../../backend/engine/src/schedule/mod.rs) retains the last failed candidate. A different computer order can change the answer. The [machine chooser](../../backend/engine/src/schedule/machine.rs) can also replace the GPU reason with the CPU reason.

1. Keep the cause for each eligible computer and relevant CPU or GPU choice. Use values already available to the scheduler for required and available capacity. Include a blocking job only when known. Offline readings are unknown.
2. Choose a stable main reason in Rust, keep the short `why` field and make the details available through the existing job detail and command. Respect a fixed target. Keep the same successful choices and priority order. Avoid sending a watch change just because a list was reordered.

**Acceptance.** Use one offline computer and one short of memory. Reverse their order. The main reason and per-computer facts must agree. Repeat with a fixed target, a busy GPU and a permitted CPU fallback. Verify the [watch output](../../backend/shared/src/queue/watch.rs) and the [capacity tests](../../backend/engine/src/schedule/tests/capacity.rs).

**Rollback.** Keep the stable summary if detailed output needs more work. No allocation depends on display text.

## 5. Estimate finish times with the actual dispatch rules

[Dispatch](../../backend/engine/src/schedule/mod.rs) can start a smaller job while an earlier job waits. The [forecast](../../backend/engine/src/schedule/forecast.rs) can advance a whole computer's calendar past an earlier free slot. This affects [progress reports](../../backend/engine/src/queue/progress.rs) even with accurate task durations.

1. At each simulated release, try waiting jobs in the same priority and manual order as dispatch. Reuse the existing read-only capacity and candidate checks. Do not change live reservations, cause a stop or make a new measurement. Preserve unknown and provisional estimates.
2. Add this deterministic case to the [dispatch tests](../../backend/engine/src/schedule/tests/dispatch.rs). One computer has eight cores and enough memory. Two four-core jobs finish at seconds 10 and 100. B comes before C at equal priority. B needs eight cores for 20 seconds and C needs four for 150 seconds. All durations are fixed.

| Expected result | C | B | Whole queue |
|---|---|---|---|
| Current forecast by inspection | 120–270 s | 100–120 s | 270 s |
| Following dispatch decisions | 10–160 s | 160–180 s | 180 s |

**Acceptance.** Compare predicted starts and ends with simulated dispatch. Repeat with C lasting 90 seconds, when B can start at 100. Keep cross-project capacity, pauses, offline computers and unknown finish times correct. Check that forecasting leaves the queue unchanged. Measure the cost separately on a representative large queue before adopting a more expensive algorithm.

**Rollback.** Keep the live scheduler untouched. Mark an unsupported forecast as uncertain if the new estimate is too costly or cannot be justified.

## Scope and checks

Use the existing [page boundaries](../../ARCHITECTURE.md). For visible changes, update the [interactive design](../../design/index.html) first and keep commands and both windows in step. The existing [rerun guide](../../docs/agents/problems.md) already covers retrying named runs and submitting changed scripts. This plan adds no new batch action, workflow graph, build-style request ledger or automatic retry policy.

For each implementation phase, preview the changed paths with `python3 -B tools/builder/test.py plan --paths <files>` and run the selected checks once. Record the run ID, evidence reused, time and outstanding checks. Use a new empty `COMSOLQ_HOME` for each engine scenario. Keep it for the intentional restart within that scenario. Use stand-ins for workers and helpers. Record any missing Windows or replay coverage separately. No live or remote solves are part of this plan.
