# COMSOL Runner verification matrix, round two

31 December 2026 · [Audit](audit.md) · [P0–P8 plan](plan.md) · [Testing guide](../../docs/testing.md)

The [phase decisions](#decisions-by-phase) summarize the accepted P0–P8 changes and open qualification work as of 1 January 2027 UTC. The matrix preserves the original acceptance criteria. The [recorded checks](#recorded-checks) list actual results, including partial runs and separate follow-up evidence.

## How to use the matrix

Start at the project root. Use the same selector for preview and execution. These are preview examples for the current runner.

```text
python3 -B tools/builder/test.py plan --paths backend/engine/src/files/clean/recovery.rs
python3 -B tools/builder/test.py plan --paths backend/engine/src/runs/windows.rs
python3 -B tools/builder/test.py plan --paths backend/engine/src/schedule/mod.rs backend/engine/src/schedule/forecast.rs
python3 -B tools/builder/test.py plan --paths frontend/windows/src/shared/contract.ts
python3 -B tools/builder/test.py plan --paths backend/engine/src/lab.rs
python3 -B tools/builder/test.py plan --module lab
python3 -B tools/builder/test.py plan --check workflow
```

For authorized execution, use `py -3 -B` on Windows. Set `RUN_HISTORY_SOURCE` to the actual caller and apply the host CPU limit sized for the job. Replace `plan` with `run` only for the reviewed scope. Preview and run the same `--paths ... --node release` for explicit host regression. Bare `--full` has no change list. Follow the project build workflow for builds. Use synthetic inputs in disposable directories with a fresh empty `COMSOLQ_HOME` for each independent engine case. Keep the same home across restarts within a case. Run no real solver, remote job, desktop session or measurement as part of ordinary routing checks.

Use disposable source copies for deliberately broken inputs. Confirm the original failure before accepting a narrower check. Remove the defect and verify the same case recovers. Keep full logs private and record only non-sensitive results.

## Acceptance matrix

| ID | Phase and input | Required evidence |
|---|---|---|
| V01 | P0 · Tracked inventory | Read the pinned Git tree, count suite declarations and apply review, manual and highest priority rules per path. Reconcile 523 paths, 44 modules and the five counts in the audit. Report ties or unknown paths. |
| V02 | P0 · Test inventory | Count literal Rust test attributes and Python test methods separately. Reconcile 451 and 87 with platform conditions, helpers and actual target listings when available. Do not count a listing as execution. |
| V03 | P0 · Discovery and dispatch | Stage one file, edit another, move a third and add a new path in a disposable checkout. Compare the union with explicit paths. Quick, Standard and Direct preserve checks and blockers. Review writes no test record. |
| V04 | P1 · Cleanup scope | Preview `files/clean.rs`, `files/clean/recovery.rs` and the latter with `files/work_tests/undo.rs`. All request T3. Daily execution stays incomplete. The undo leaf alone selects `files`. |
| V05 | P1 · Move interruption | In `files/work_tests/undo.rs` interrupt clean and undo during linking, moving and after commit. Restart twice. Compare both names, bytes, owner and undo deadline. A conflict preserves both files and the journal. A reused event number cannot prove commit. |
| V06 | P1 · Host mismatch | On Mac a Windows-only edit leaves named Windows work open even after Mac regression. Check the reverse with `runs/unix/mac.rs`. For a mixed common-worker edit retain local tests. Linux-only sources stay open without Linux proof. |
| V07 | P1 · Windows worker | Verify actual Windows cases for job limits, descendant freeze, reopening only the live job and the `windows_startup` empty, partial and mismatched journals. A mismatched process remains untouched. No second launch or helper-only invocation. |
| V08 | P2 · Scheduler export | Rename `plan_checked` in a disposable library and its internal callers. The binary must detect the stale import. Restore it and require `plan_uses_the_matching_peaks_and_never_starts_unchecked_jobs` plus the library scheduler cases. |
| V09 | P2 · Forecast and test leaves | A changed forecast export reaches `queue/progress.rs`. With four cores free at 10 seconds and four more at 100, expect the small run to finish at 160 and the eight-core run at 180. Live state stays unchanged. A test leaf alone keeps `schedule`. |
| V10 | P2 · Generated contract | Add an unused field to the generated text, then try a missing file. The Windows Rust case must fail both without writing, even if the parent environment requests refresh. Verify explicit regeneration separately and run the consumer on the corrected input. |
| V11 | P2 · Native union | A Rust view change keeps Windows comparison and Mac bridge requirements. Windows host regression runs the comparison before Vite, with one matching type check. An isolated TypeScript source still gets its own check. An unavailable host stays open. |
| V12 | P3 · Lab parity | Compare both lab source paths with `--module lab`. Each names the separate `test-lab` build and selects `history` and `scenarios`. No command begins a build or workload during preview. |
| V13 | P3 · Suite gaps | Compare `clients`, `gateway`, `database-check` and `links` to one owned path each. Preserve declared gaps once. A direct `--check` retains its narrower meaning. Module-only Swift is rejected without source files. |
| V14 | P3 · Escalation | Combine a lab path, schema and adapter source. Keep the feature gap, original reasons, retained checks and deferred adapter. Add a manual or unknown path and confirm the release selection blocks. |
| V15 | P4 · Replay reconciliation | Compare the current ignored engine list, selected prefixes and passed names on each host. The source groups are worker 5, remote worker 4, submission 4, gateway 3, remote execution 3, sizing 1 and doors 1. Explain any drift. Ordinary cases remain outside this pass. |
| V16 | P4 · False success | Feed the parser a missing sibling case, duplicate, ignored case, failure with exit zero, malformed output and empty listing. A neighboring pass cannot satisfy an absent name. A listing failure or unknown prefix blocks acceptance. Preserve failure and cancellation status. |
| V17 | P4 · Replay effects | A focused gateway selection stays partial. Isolated replay preserves captured input bytes and unacknowledged output. A refused stop keeps the worker and booking. A later force stop reaches that worker. Only fresh preparation refusal can end the attempt before launch. |
| V18 | P4 · Existing selection | Compare separate and grouped `files` and `operations` names. Each filter needs a pass. Keep one elapsed value per process. Jobs and Projects retain both frame and integration tests. A complete pages library absorbs only library filters. |
| V19 | P5 · Read count | Count reads for the same six page blocks before and after. For the 143 tracked eligible inputs expect 572 then 143 calls. Reconcile any extra generated files separately. An unsupported suffix is never read. |
| V20 | P5 · Boundary failures | Put two different cross-page references in one source and remove a required page directory in a fixture. Compare all findings and their order. A read failure remains visible. |
| V21 | P5 · CSS ownership | Preview all 26 tracked CSS paths separately. Only the design palette, generated Windows tokens and two file-kind lists retain `colours`. The other 22 keep page separation. Combining an ordinary style and a hue input restores both checks once. |
| V22 | P5 · Independent values | Change a generated Swift value, swap file-kind hues, then introduce a generator error with matching regenerated output. Confirm stale-file and independent value checks still detect their respective failures. |
| V23 | P6 · Isolated scripts | Preview and execute each Python test-only path alone. History keeps its 14 methods and scenarios its seven at this revision. A deliberately failing method fails the owner. Compare physical launches from three to one and two to one respectively. |
| V24 | P6 · Shared inputs | Add `tools/builder/test.py` to the history edit and `tools/scenarios/remote.py` to the scenario edit. Restore the applicable workflow, history, scenario and guard checks. A missing script cannot pass as zero cases. |
| V25 | P6 · Folder guards | Run only `BridgeFolders` without prepared programs. Reject a parent traversal and a changed root. The helper cannot remove the queue folder. Both methods run without an engine, helper process, connection or build. |
| V26 | P6 · Client regression | In an authorized host run keep six Jobs and six Bridge methods once each. Reconnect recovers both pause edges. A fetch conflict preserves existing bytes. A successful fetch matches hashes. Each process case owns a distinct home and cleanup. |
| V27 | P7 · Host and lab | Inspect the host and lab driver tests for one rules pass and one full project step within a full lab run. A failed prerequisite blocks dependent steps. Keep the separate feature build. Check database integrity, undo and the 12,000-job workload independently of timing. |
| V28 | P7 · Recording and inventory | One parent record owns nested work. Missing caller stops execution. Preview writes none. Workload keys match checks and suites. A deferred adapter remains open until separately verified. |
| V29 | P7 · Public guide | Compare published examples with actual previews and relative links. Confirm the five pages, two native hosts, explicit contract refresh, separate visual checks and no permission implied by a gap. |
| V30 | P8 · Corrected comparison | Compare the same batches at P0, after coverage repairs and after reductions. List added consumer proof, omitted checks, changed physical launches and unresolved dependencies separately. |
| V31 | P8 · Evidence validity | Reuse a passing result only for unchanged inputs, dependencies, fixtures, host, target and features. A changed generated file invalidates its consumer proof. Failed, partial, skipped and cancelled steps cannot certify a change. |
| V32 | P8 · Reversal | For each rejected cut restore only its previous broader route. Repeat the failing example and its nearest mixed scope. Confirm P1–P4 coverage remains and record the result below. |

## Comparison rules

Count planned names, actual processes, file reads and executed cases separately. A cheaper plan that skipped a required case fails acceptance. A batch with the same selected check twice can already run it once. Do not add single-file projections to batch results.

For a later timing claim, isolate the host, match toolchains, workload, power conditions and cache state, and separate cold and warm samples. Record queue delay separately from step and total elapsed time. Repeat both versions under matched conditions and report sample count, median, spread and resource cost. Treat the three single observations in the audit as context. Keep timing work separate from functional verification.

## Decision ledger

Reference `ea539a8a45e9a964dc950f1b209232bbc966148e` on main, 1 January 2027 UTC.
The working changes are confined to the selector, host driver, evidence parser, their tests and
workload declarations, module suites, this ledger and the testing guide. No engine, app, database,
generated contract or queue data changed. Scope names below follow the [testing guide](../../docs/testing.md).
Commands use `python3 -B tools/builder/test.py plan` and then `run` with identical arguments,
or `py -3 -B` on Windows. Direct probes use a parent run record. All timings below are single
functional observations from the host recorder. CPU seconds are reported only when available.
Shared queue delay is excluded. No speed or timing budget is certified.

### Matched previews

60 selectors were compared on macOS at P0, after P1–P4 and after P5–P6. They cover 26 CSS
files, fourteen engine inputs, eight other single inputs, seven mixed selections and five modules.
These are plans, not executions.

| Phase | Modules | Review / T1 / T2 / T3 / manual | Change to the preceding selection |
|---|---:|---|---|
| P0 | 44 | 39 / 307 / 137 / 31 / 9 | All 523 tracked paths classified without ties or unknowns. |
| P1–P4 | 51 | 39 / 304 / 139 / 32 / 9 | Ten check sets changed. Recovery moved to T3. Three public boundaries moved from T1 to T2. Wrong-host worker selections remain deferred. |
| P5–P6 | 56 | 39 / 304 / 139 / 32 / 9 | 29 check sets changed. 22 single styles lost the colour check, two scripts lost companion launches and five client or scenario selections gained folder guards. |

The denominator stays at 523 for this comparison. The 12 new suite files themselves select
`workflow`. At P0 the Rust source has 451 test attributes. Of 89 Python functions beginning with
`test_`, two are standalone helpers (`test_env` and `test_queue`), leaving 87 methods.
The two workflow scripts now have 29 and 28 methods. Source counts include ignored cases,
platform-specific code and helper children. Only the run records below count as execution.

### Recorded checks

- **Mac consumers** · Standard `--paths` with `schedule/mod.rs`, `schedule/forecast.rs`,
  `files/work_tests/undo.rs`, `operations/tests/moves.rs`, `runs/unix/mac.rs` under
  `backend/engine/src/`. `run-e965da941589471e9f37f26ba2c6a5d2` passed in 8.836 s
  (3.369 CPU s). One binary process passed 17 engine, 21 files, 37 operations and 13 queue
  cases. One library process passed 41 runs and 33 schedule cases. Their 3 and 11 ignored
  cases are excluded. The three interrupted move parents verified two restarts, bytes, paths,
  event ownership, reuse and deadlines. The planning consumer, forecast gap example,
  seeded queues, Unix reaper and Mac leader check all passed.
- **Mac workflow** · Quick `--paths` with `tools/builder/{plan,test_plan,test_execution}.py`
  and all 15 changed module declarations. `run-c86cec58ded84ab897446a3fec44b6e2` passed
  29 planning and 28 execution methods in 707 ms (0.678 CPU s). Includes negative listing,
  case identity, cancellation, host mismatch, native prerequisites, lab and workload checks.
  `--rules` passed all five inspections in `run-002586cf964b4a55aa35077b6ac6bae1`,
  240 ms (0.206 CPU s), including links and the design example.
- **Mac script isolation** · Quick `--paths tools/test_check_history.py` ran the same 14
  methods. P0 `run-372b261eda2a4f20988e4d3da5af61cf` launched three scripts
  (1,779 ms, 1.692 CPU s). Current `run-bec8cb883bb34b5286172b95fdc18bc0` launched one
  (1,287 ms, 1.215 CPU s). Quick `--paths tools/test_scenarios.py` kept all seven methods.
  P0 `run-ec0714cfa38d4384b9e2d85b507396d3` launched two scripts (1,370 ms, 1.278 CPU s).
  Current `run-feaf65e2568545d1941479525137d270` launched one (74 ms, 0.065 CPU s).
  Quick `--check bridge-folders` passed both private-path and ownership cases without
  launching a client in `run-2478b862c6354310a4a54816dfd741b6` (48 ms, 0.045 CPU s).
- **Mac negative fixtures** · Direct workflow probe `run-f5fc042846d744cfa4bfa7d84f7b996b`
  (2,403 ms, 2.242 CPU s) passed on disposable copies. A staged file, an unstaged file,
  both ends of a move and one new file matched explicit selection in all three modes.
  Instrumented reads fell from 572 to 143 on the same six blocks. Both algorithms reported
  the same two cross-page violations followed by the missing folder, skipped an unsupported
  suffix and propagated a read error. A stale Swift token, an incorrect generator with matching
  output and each reordered hue list failed independently. Correct values passed again.
  Deliberate scenario failure and removal produced `run-c5370b1e6b9a4e159211a2c8d6500222`
  and `run-f19ec5b47bce48a3b42a7fbf8452dd23`. The same history mutations produced
  `run-700d39a5d899426bbf5e3487d6274cdd` and `run-b58c01ef9e934b2894f43fec64c6fe40`.
  All four child runs failed as expected. Their failures certify no passing behavior.
- **Mac replay and grouping** · The isolated `host.replay_tests` step used the existing debug
  replay program and a fresh private home in `run-df21a8b3f4c54e38b68cd9d30ec03a93`,
  7.195 s (4.311 CPU s). One 214 ms listing and one 6,976 ms replay process matched all 21
  names. Worker, remote worker, submission, gateway, remote execution, sizing and doors
  passed 5, 4, 4, 3, 3, 1 and 1 respectively. Zero skipped. Includes capture, acknowledgment,
  refusal, force-stop and preparation cases. The separate Direct gateway path
  `backend/engine/src/gateway/tests.rs` correctly stayed **partial** in
  `run-30f21f6e6b3b43688a830e88f96ca64d` (2.776 s, 0.306 CPU s). Three integration
  cases passed and replay remained deferred. Direct `--check files`
  `run-6e6d57e92f6f4b9f831b1c0de0ea8bbb` (920 ms, 8.257 CPU s) and `--check operations`
  `run-601e89f3137c407c9af55049df8a54b8` (1,204 ms, 14.360 CPU s) returned the same
  case names and outcomes as the grouped binary check, including one ignored case each.
- **Mac clients** · Standalone `python3 -B tools/check_jobs.py`
  `run-c645f303cab44df5b8d46e7cb055d528` (24.184 s, 2.241 CPU s) and
  `python3 -B tools/check_bridge.py` `run-34a6e8a23daa44db8da4169864560e5c`
  (20.514 s, 5.959 CPU s) passed six methods each with the existing debug programs,
  private copies and fresh per-case homes. Includes watch recovery, transfer conflicts,
  hashes and the two folder guards in one combined Bridge launch. Reused programs for
  these runs do not establish a fresh build or release qualification.
- **Windows worker** · Same pinned revision and tooling patch in a disposable detached
  worktree with two Cargo jobs and CPU limits. The first attempt
  `run-f0dde7ea9e674c508f9bca2dc1c21286` (51 ms) failed before Cargo with Windows error 448.
  Using the physical installed toolchain and copied test dependencies, Direct `--paths`
  for `runs/windows.rs` and `runs/windows/resources.rs` under `backend/engine/src/`
  passed 48 cases in `run-dd58d75bc4a94259b192ae7ff65375c4` (77.521 s).
  Confirmed all three job lifecycle parents and six startup parents, including empty,
  partial and mismatched journals. Twelve ignored cases, including the two private
  children, were excluded. Windows records did not provide CPU seconds.
- **Windows contract** · Direct `--paths frontend/windows/src/shared/contract.ts`.
  An extra unused declaration failed `run-bc0fc69e827e40118885ccfa1459887e`
  (237.645 s including cold compilation). Removing the file failed
  `run-3138a5d23ac04d599ab881c29a9707c2` (6.546 s). Both left the input untouched
  despite an inherited refresh flag and blocked TypeScript. Explicit refresh with
  `cargo test --locked -p comsol-runner-windows --test contract` passed
  `run-827a718f721e4d8abf0282a950240c16` (6.126 s), matching the original after
  line-ending normalization. `run-9b3e587289264e0dac3ec615df9ac119` passed the exact
  contract, page separation and one TypeScript check (11.537 s).
- **Windows replay** · Isolated `host.replay_tests` with the existing Windows debug
  replay program passed all 21 listed names in the same seven groups as the Mac.
  `run-3497c522e5b34ac7979320536e117a2d` took 48.317 s. The listing took 35.055 s
  and the run took 13.233 s. No failed or ignored replay cases. Windows retained a handle
  to the empty fixture root during cleanup. After the wrapper exited the empty root was
  removed and both the clean original checkout and absence of temporary worktrees verified.
- **Mac export mutation** · Direct disposable Cargo tests used
  `cargo test --offline --locked -j 2 -p comsolq-engine` with `--lib -- schedule::`
  and `--bin comsolq-engine -- engine:: queue::`. The initial fixture missed an internal
  caller in `schedule/tests.rs`, so `run-71bf4f18dbd94383811654a9a7e9cdf1` (11.001 s,
  19.772 CPU s) failed too early and was discarded. After correcting the fixture,
  `run-b0d786c867784cdc90be9fb04f3213dd` (27.239 s, 47.792 CPU s) passed the library
  with renamed exports. The binary rejected both stale imports in `engine/planning.rs`
  and `queue/progress.rs`. Restoring the originals passed 30 binary and 33 library cases.
- **Mac database** · Direct functional probe of the existing database driver, with timing
  disabled in the disposable harness. The first probe counted five running jobs as completed
  and failed its own setup assertion in `run-89cad1f4cade4e9ebd51aee59adaee65`
  (1.728 s, 1.693 CPU s). Counting completed rows by `ended_at` verified 12,000 completed
  jobs among 12,200 total, 480,000 steps, 19 query plans, order, all 1,321 restored files
  and three interrupted-write integrity checks. `run-2ba0cbbc7a654045aa1598152cd9d228`
  passed in 6.015 s (4.152 CPU s). No database timing conclusion.

- **Mac changed path union** · Quick `--paths` for all changed paths in `tools/`,
  `docs/` and this review directory. `run-a30bc796380242c28a54b5111c68efdd`
  (1.943 s, 1.802 CPU s) passed all 71 history and workflow methods, but the receipt
  remained **partial** with exit 1 because `tools/builder/config/workloads.json`
  selects the separate Builder adapter verification. No manual or unknown paths.
- **Mac Builder adapter** · From the Builder checkout, `./builder plan verify comsolrunner --json`
  selected one two-core step. `./builder verify comsolrunner --json` passed in 4.290 s
  under Builder run `1798766195937934000-73331` with exit 0, nine tests passed, none
  ignored and Clippy passed. Builder reported removing 873 generated cache entries
  (104.4 MiB) during its own cleanup. This closes the separate adapter obligation.
  The original changed-path receipt remains partial.

### Decisions by phase

| Phase | Rows | Decision | Basis and open work |
|---|---|---|---|
| P0 | V01–V03 | Accept reference | The pinned tree, case declarations, ownership, Git discovery and three dispatch modes agree. Review and missing-caller guards remain covered. |
| P1 | V04–V07 | Accept routing | T3 covers both cleanup paths. Mac and Windows worker parents passed. Linux-only work stays explicitly deferred without a Linux run. No real restart probe. |
| P2 | V08–V11 | Accept scheduler and native selection | Library and binary consumers both ran. The driver keeps a Windows comparison before one Vite pass and names the separate Mac bridge obligation. Native release builds remain outside this check. |
| P3 | V12–V14 | Accept | Lab, clients, gateway, database and links agree by path and module. The mixed lab/schema/adapter plan keeps the feature requirement and deferred adapter. Unknown or manual inputs still block release. |
| P4 | V15–V18 | Accept exact reconciliation | One listing feeds the replay process. Missing, duplicate, extra, malformed, ignored and failed results, listing failure and cancellation all have negative checks. Grouped case sets match. |
| P5 | V19–V22 | Accept both cuts | Actual reads fell by 429 on the pinned fixture with no change to findings. Of 26 CSS previews, exactly the palette, generated Windows tokens and both file-kind lists keep colour checks. The 22 omitted selections are single-file comparisons. |
| P6 | V23–V26 | Accept both script cuts and focused guards | The two independent edits saved three observed launches in total. The mixed cases restore consumers, full Bridge still owns all six methods, and neither a missing nor a failing script passed. |
| P7 | V27–V29 | Accept driver checks and guide | Driver tests cover one rules pass and one full project step before the separate lab build, failed prerequisites, nested records and workload coverage. The driver tests use doubles. Separate adapter tests and Clippy passed. Neither host regression nor a lab build was requested through the selector. |
| P8 | V30–V32 | Accept measured reductions only | No cut lost a required failure signal, so there was no rejected route to restore. No host, feature or generated-input evidence was transferred across mismatched inputs. No claim about elapsed-time improvement. |

Open qualification includes full host regression, the lab
feature build, Linux-specific execution, desktop appearance, real solves, remote jobs and
performance budgets. No release or installation is implied. The standalone checks above
do not upgrade a partial gateway or adapter receipt.
