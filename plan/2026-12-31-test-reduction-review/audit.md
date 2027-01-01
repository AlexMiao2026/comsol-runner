# COMSOL Runner test review, round two

31 December 2026 · Source at `ea539a8a45e9a964dc950f1b209232bbc966148e` on main · [Phase plan](plan.md) · [Verification and ledger](verification.md)

**Baseline before P0–P8.** At the pinned revision, a change to interrupted file recovery could bypass host regression. A Mac could pass the selected tests for a Windows process change without compiling that file. The findings and recommendations below describe that revision.

The source review used tracked names and suite rules. It started no tests, builds or solves. For the subsequent implementation, see the [recorded checks](verification.md#recorded-checks) and [phase decisions](verification.md#decisions-by-phase) from 1 January 2027 UTC.

## What runs where

```text
changed paths -> suites.py -> plan.py -> test.py -> focused checks
explicit module -------^         |            |
named check ---------------------+            +-> host.py -> host regression
                                 |                              |
                           reasons and gaps          ordinary Rust, replay,
                                                    clients, database, native
```

[Architecture](../../ARCHITECTURE.md) gives the queue one writer. The engine binary uses the scheduler library, owns the database and recovers interrupted moves. Rust pages turn engine state into views for both windows. Each arrow can fail even if the code at one end passes its own tests.

## Baseline inventory

The [suite loader](../../tools/testing/suites.py) read 44 [module files](../../tools/testing/modules). For each tracked path, first separate review and manual inputs. Otherwise take the one highest priority match. A tie is an error. The 523 paths at this revision include 39 review, 307 T1, 137 T2, 31 T3 and nine manual paths. No unknown path or tied winner appeared. This counts each file alone. A mixed edit can replace several focused checks with one regression request.

| Source | Declarations | What can change the executed set |
|---|---:|---|
| Rust engine | 288 | Library, binary, integration tests, platform conditions, helper children and ignored replay cases |
| Rust pages, CLI, shared | 103, 38, 7 | Library and window targets differ. Live pages require prepared programs. |
| Windows Rust and Builder Rust | 6, 9 | Windows host and separate adapter verification |
| Python planning and execution | 26, 23 | Both scripts run under `workflow`. |
| Python history, scenarios, packaging | 14, 7, 5 | Some checks require a specific host or tools. |
| Python Jobs and Bridge | 6, 6 | Ten use programs. Two check folder rules alone. |

Totals are 451 lines declaring Rust `#[test]` cases and 87 Python `def test_*` methods. A method can check many inputs. Swift parsing, TypeScript, database checks, generated files and scenarios are separate. These counts give no estimate of test quality or elapsed time.

## What changed since the first review

The [earlier results](../2026-12-29-test-reduction/verification.md#execution-results) describe work already done. Keep the following behavior.

- Gateway still selects `whole-way` and deferred `replay`. A focused pass of the integration binary cannot prove that a helper keeps unacknowledged output. [Host replay](../../tools/builder/host.py) lists ignored names and runs the matching prefixes in an isolated home.
- The [old reference](../2026-12-29-test-reduction/reference.md) listed 18 engine cases requiring replay. The seven source groups now contain **21**. Two new worker cases cover fresh preparation refusal and forced stop after ordinary stop fails. A third checks the same worker and booking after refusal in [remote execution](../../backend/engine/src/execution/remote_tests.rs). An earlier pass of 18 cases cannot cover the new three.
- Jobs and Projects select the `window::` library cases through `page-frame` and the separate `window` integration target. Keep both. A full pages library absorbs its filters. Compatible Cargo filters already share a process and the 24 included test leaves keep their owner.
- The Windows contract comparison is already read-only in verification. Full Windows checks run it before Vite. Client setup is shared, database results separate timing from correctness, and host regression keeps replaced check names in `retained`. Do not count any of these earlier changes as new savings.

## Gaps at the pinned revision

| ID | Baseline selection and failure it could miss | Decision |
|---|---|---|
| A1 | The [regression suite](../../tools/testing/modules/regression/suite.json) names `files/clean.rs` but omits [clean/recovery.rs](../../backend/engine/src/files/clean/recovery.rs). The latter gets T2 `files` and `whole-way`. It saves the move journal, checks ownership and reconciles committed events at [engine startup](../../backend/engine/src/engine.rs#L85). A repeated restart could restore a committed deletion or discard the journal on conflict. | P1. Give the entire production cleanup subtree the same T3 rule. Keep focused undo tests. |
| A2 | [runs/mod.rs](../../backend/engine/src/runs/mod.rs#L21) compiles `windows.rs` only on Windows. The `runs::` filter can pass on Mac through unrelated cases. The same applies to `windows/resources.rs` and the opposite direction for host-specific Unix files. A wrong process identity could reopen an unrelated worker. | P1. Require the matching host and cases. Preserve unmet host work through escalation. |
| A3 | [schedule/mod.rs](../../backend/engine/src/schedule/mod.rs#L148) selects only the library. The binary imports `plan_checked` as `plan` in [planning.rs](../../backend/engine/src/engine/planning.rs#L8). A renamed export with updated library callers can leave the binary broken. The same library-only selection covers the public forecast used by [queue progress](../../backend/engine/src/queue/progress.rs#L4). | P2. Include the binary consumer on the public boundary. Preserve focused scheduling tests for internal work. |
| A4 | [contract.ts](../../frontend/windows/src/shared/contract.ts) falls under `pages-apart` and `typescript`. Page separation scans page directories. TypeScript can accept an extra unused field. Only the Windows host route ran the [exact Rust comparison](../../frontend/windows/src-tauri/tests/contract.rs) through the planner. | P2. Require the exact comparison for this generated file, including a deletion. Keep the TypeScript consumer. |
| A5 | In [plan.py](../../tools/builder/plan.py) only the path loop copies `suite.gaps`. Both lab selectors ask for `history` and `scenarios`, but `--module lab` drops the [test-lab feature requirement](../../tools/testing/modules/lab/suite.json). Python doubles can pass with broken Rust lab code. | P3. Carry the same declared gaps for paths and modules. Keep individual checks narrow. |
| A6 | [Result parsing](../../tools/builder/diagnostics.py) counts matching text. A positive result for a prefix cannot establish that every expected case ran. The host used its ignored-case list only to find uncovered prefixes. | P4. Compare the listed and executed replay names. Keep per-filter checks and all failure details. |

## Work worth removing

| ID | Source evidence | Proposed reduction and limit |
|---|---|---|
| B1 | [pages_apart](../../tools/builder/host.py#L53) reads a recognized source once for each of four other pages. At the pinned tree the six blocks have 29, 11, 38, 21, 21 and 23 eligible tracked files in source order. | P5. Read each eligible file once. For those 143 files the loop would issue 143 reads instead of 572. Keep all comparisons and all findings. This is a count of calls in the loop. |
| B2 | [colours](../../tools/builder/host.py#L83) and [the generator](../../tools/design_tokens.py) use two CSS files in each tree. The other 12 of 14 design styles and 10 of 12 Windows styles also select `colours`. | P5. Remove 22 unrelated selections across 22 single-file previews. Keep page separation, both file-kind lists, generated values and full rules. A batch already deduplicates check names. |
| B3 | A lone `tools/test_check_history.py` edit adds both workflow scripts. A lone `tools/test_scenarios.py` edit adds the history script. The other suites exercise the runners and scenario code independently. | P6. Keep each edited test script and remove the three companion launches across these two separate examples. Restore the union when a runner or shared input changes. |
| B4 | [BridgeFolders](../../tools/check_bridge.py#L37) checks command paths and ownership without starting the engine. The other four Bridge cases need local programs. | P6. Offer the two guards separately for their inputs. Avoid preparing programs just to check folders. Keep all six cases in full regression and the process requirement for mixed edits. |

## Cost evidence and limits

Successful tiered Mac steps from 30–31 December before 23:33 UTC on 31 December give one observation each. The `mac` step took 33.66 s, `jobs` 24.72 s and `bridge` 20.65 s. These are three different steps, each with **n = 1**. Cache state, preparation cost and contention are unresolved. The sample does not measure B1–B4. Keep native compilation, client restarts, helper reconnects and independent private homes. Do not estimate a speedup from the counts or these observations. See the [comparison rules](verification.md#comparison-rules).
