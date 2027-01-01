# COMSOL Runner implementation plan, round two

31 December 2026 · P0–P8 implemented 1 January 2027 UTC · [Baseline audit](audit.md) · [Decisions and open checks](verification.md#decisions-by-phase)

The steps below describe the implementation and its rollback criteria. The [recorded checks](verification.md#recorded-checks) cover the Mac and Windows tests, failure examples and measured reductions. Full release qualification remains separate. Production behavior, public commands and queue data did not change.

```text
P0 reference -> P1 recovery and hosts -> P2 consumers -> P3 module gaps
                                                                |
P8 decision <- P7 full comparison <- P6 test scripts <- P5 rules <- P4 replay
```

Paths below are relative to the repository. Suite names refer to `tools/testing/modules/<name>/suite.json`. Keep commands in `tools/builder/test.py` or `host.py`. Change `tools/builder/config/workloads.json` with each new module or check. Extend the nearest table in `tools/builder/test_plan.py` for each route. Keep one writer at a time for shared files. Each phase has its own decision in the [ledger](verification.md#decision-ledger).

## P0 · Pin the working reference

- Record the input revision and changed paths in the ledger. Read `tools/testing/suites.py`, all suite files and `tools/builder/{plan,test,host}.py`. Reconcile tracked paths, owners, priorities, reasons, gaps and physical command groups with the [inventory](audit.md#baseline-inventory).
- Save separate previews for the single and mixed inputs below. Include both ends of moves, missing files, review paths, manual and unknown inputs. Use the earlier [reference](../2026-12-29-test-reduction/reference.md) only to explain changes.
- **Remove** nothing. Keep the first round's coverage and distinguish source names, listed names and executed cases.
- **Check and exit** with V01–V03. Explain every discrepancy before using the counts. **Rollback** by discarding the mismatched comparison and taking both previews on the same inputs.

## P1 · Protect file recovery and platform work

- Add `backend/engine/src/files/clean/**` beside `clean.rs` in `regression`. Leave `files/work_tests/*.rs` in `files-tests`. A mixed selection follows the production risk. In `test_plan.py` cover the nested recovery file alone and with an undo leaf.
- Map `runs/windows.rs`, `runs/windows/**`, `runs/unix.rs`, `runs/unix/mac.rs` and `runs/unix/linux.rs` under `backend/engine/src/` to their actual compile conditions. Use specific suite rules and one host decision in `tools/builder/plan.py`. Pass the execution host from the runner and recompute it on the worker. Treat shared Unix code separately from a single OS implementation.
- In `test.py` retain an unmet platform requirement as deferred work including under T3. On the correct host require the relevant parent cases from `runs/windows.rs` and `runs/worker/tests.rs`. If a platform has no available runner, record the open requirement. Never start ignored children directly.
- **Remove** a wrong-host `runs` launch only for an isolated platform edit with no other local consumer. Keep common worker checks for mixed edits, the isolated restart cases and explicit approval for the real restart probe.
- **Check and exit** with V04–V07. A recovery edit requests T3 and unrelated passing cases cannot clear platform work. **Rollback** to broader affected checks with explicit host gaps. Keep T3 on recovery.

## P2 · Reach the scheduler and contract consumers

- Add a higher priority T2 owner for `backend/engine/src/schedule/mod.rs` with `schedule` and `engine`. The first runs the library, the second compiles and tests the binary that uses `engine/planning.rs`. Route the re-exported `schedule/forecast.rs` to `schedule` and `queue` for `queue/progress.rs`. Combine binary filters when both change. Keep `schedule/tests/*.rs` focused. Update the product cases in `test_plan.py` that originally expected only `schedule` for `mod.rs` and `forecast.rs`.
- Give `frontend/windows/src/shared/contract.ts` an exact owner above `typescript`. Add the focused Windows package test `--test contract` using `host.test_env` and the existing contract case name. Require a passed case before accepting the TypeScript consumer. A missing file fails comparison. Keep regeneration explicit and outside verification.
- Use P1's host handling when Windows is unavailable. Preserve both native obligations for a changed Rust view or action. Reuse the Windows host package test and Vite type check when they already cover the same request.
- **Remove** duplicate contract and type checks within a matching full run. Keep the two distinct scheduler targets, the seeded queue, standalone TypeScript, page separation and Mac binding proof.
- **Check and exit** with V08–V11. Detect a broken export and stale generated field independently. **Rollback** to both engine targets and full Windows verification until focused evidence agrees.

## P3 · Keep declared gaps for a module

- In `tools/builder/plan.py` collect each selected suite's checks, preference, tier and declared gaps once for both paths and modules. Preserve reasons by original input. Leave manual rules, exact replay files, wire changes and host decisions tied to their real inputs.
- Compare `lab`, `clients`, `gateway`, `database-check` and `links` with representative paths in `test_plan.py`. Use `--check` only for individual checks. Keep Swift's input requirement and the ban on release with a module selector.
- **Remove** repeated gap strings after union. Keep every distinct obligation, including the separate lab build and the limit of database timing evidence. A gap alone never authorizes a build.
- **Check and exit** with V12–V14. Module and path previews agree on suite-level obligations and mixed selections retain their reasons. **Rollback** by surfacing the missing obligations explicitly and retaining the path preview as evidence.

## P4 · Prove the replay cases actually ran

- Reuse the existing ignored-case listing in `tools/builder/host.py`. Return the expected replay names and reject failed listings, unknown prefixes and ambiguous identities before claiming coverage. Keep non-replay helpers out. Use the same package, targets and environment for the run.
- In `tools/builder/{diagnostics,checks}.py` compare expected names with observed successful cases, accounting for duplicates. Reject missing, failed or ignored cases even alongside passes under the same prefix. Keep both output streams for diagnosis. Use `test_execution.py` for synthetic missing-name, malformed output, cancellation and failed-child cases.
- **Remove** the need for a second discovery pass by passing the existing listing forward. Keep the prefix guard, required replay home, ordinary tests, private children, first failure and one duration per physical process. Add no listing to daily focused checks.
- **Check and exit** with V15–V18. Reconcile all current replay names and preserve grouping evidence. **Rollback** to separate affected targets with unresolved names marked incomplete. Never accept prefix counts as proof of a missing case.

## P5 · Read each page file once and narrow colour checks

- In `tools/builder/host.py` read a recognized file after checking its suffix and before iterating over other pages. Reuse that text for every comparison. Preserve folder checks, regular expressions, traversal order and all diagnostics. Keep the text local to one file.
- Update `windows-styles` and add a more specific rule for design CSS. Route ordinary styles to `pages-apart`. Keep `design/files/files.css` and `frontend/windows/src/files/files.css` on both checks with higher priority. Keep `design/shared/look.css`, generated tokens and `tools/design_tokens.py` on `colours`. Avoid priority ties. Leave unrelated design inputs alone.
- **Remove** repeated reads and the unrelated colour selections in B1–B2. Keep the independent generator comparison, hue order, complete rules pass and separate visual review.
- **Check and exit** with V19–V22. Compare complete findings and actual read counts on the same input set. **Rollback** each optimization independently if diagnostics change or a colour input loses coverage.

## P6 · Narrow test-only Python edits and isolate folder guards

- Give exactly `tools/test_check_history.py` and `tools/test_scenarios.py` higher priority test-only routes to `history` and `scenarios` respectively. Keep the broader `history` and `scenarios` modules for production inputs. Include both scopes on mixed changes and fail on missing tests.
- Add a focused `BridgeFolders` selection in `tools/builder/test.py` using the existing class in `tools/check_bridge.py`. Route the folder operations in `tools/scenarios/node.py` and `remote.py` to these guards alongside their current checks. Keep `clients` deferred replay for the combined script. For full regression run the complete script once.
- **Remove** only the companion Python launches in B3 and avoid running a full client setup solely for guard evidence. Keep both workflow scripts for planner changes, host history checks, six Jobs methods, four Bridge process methods and two guards. Keep isolated queues and independent copies.
- **Check and exit** with V23–V26. Guard-only selection starts no engine and shared changes retain affected checks. **Rollback** to paired Python routes and the full affected client script when ownership is uncertain.

## P7 · Compare full behavior and update guidance

- Review `tools/builder/{host,lab,queue_entry}.py`, `tools/test_check_history.py` and `tools/builder/config/workloads.json`. Confirm one host project step per full lab run, one owner per record, separate feature builds and accurate host gaps. Preserve the 12,000-job database workload.
- Update `docs/testing.md` with accepted examples for cleanup, host-only changes, the generated file, the scheduler and test-only edits. Update `docs/scenarios.md` only if the lab instructions change. Keep `ARCHITECTURE.md` aligned with explicit generation.
- **Remove** stale guidance and duplicate invocations for identical inputs already proved in the same scope. Keep release qualification on both hosts, build verification, visual work, measurements and real solves separate.
- **Check and exit** with V27–V29. The public guide matches actual selection and no skipped step is credited. **Rollback** unverified shortcuts and document the broader route.

## P8 · Decide each reduction separately

- Complete the [ledger](verification.md#decision-ledger) with actual revisions, checks, case sets, costs, gaps and decisions. Compare P5 and P6 against the corrected P1–P4 selection, then explain all differences from P0. Use the same path batches and hosts.
- **Remove** only work whose absence preserves every required failure signal. Keep any unresolved route broad. No target for deleted assertions or elapsed time applies.
- **Check and exit** with V30–V32. Every difference has a reason and every accepted cut has evidence. **Rollback** the smallest failing change, recheck its affected examples and keep the independent coverage repairs.
