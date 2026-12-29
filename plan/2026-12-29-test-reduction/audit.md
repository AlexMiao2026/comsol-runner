# COMSOL Runner test and check audit

29 December 2026 · Baseline `43db6529f77959cd0b1624defa5e7b4cf359fa97` on `main` · [Execution plan](plan.md) · [Verification](verification.md)

**Fix two misleading results first.** All three gateway tests can pass without exercising the gateway. Changes to Jobs and Projects skip the Rust tests that actually open those pages. Then cut repeated Cargo launches, broad checks on test-only edits and repeated setup in host regression. Keep independent checks for data loss, process recovery, queue ownership, message delivery and native contracts.

This is a source audit and a proposal. It uses tracked code, existing project test summaries and the current selector applied to Git paths. No new test, build, scenario, native interaction or timing run was made for this audit. No changes to the current rules or executable behavior are implied.

## How the checks fit together

```text
Git paths or explicit scope -> tools/builder/test.py -> plan.py + 38 suite files
                                    |                       |
                                dispatch             reasons and gaps
                                    |
                +-------------------+----------------------+
             focused              rules               host regression
          Cargo / Python      static checks       rules + tests + builds
          Swift / tsc                             replay + CLI + database
                                                           ^
             tools/check_scenarios.py -> lab.py --full ----+
                                      -> separate lab build and workload
```

The queue engine owns jobs and the database. The CLI can issue a request directly or print a page. The Rust window turns actions into requests and state into views. Both desktop clients consume those views. The helper transfers inputs, events and results. For example, a command can display a successful fetch while a helper has already discarded an unacknowledged result.

| Entry | What it actually covers |
|---|---|
| [Suites](../../tools/testing/suites.py) and [planner](../../tools/builder/plan.py) | Highest priority path wins. Equal top priorities fail. Explicit modules include consumers. Named checks can omit them. Sets remove duplicate names and `pages` absorbs `page-*` checks. |
| [Runner](../../tools/builder/test.py) | Unions staged, unstaged and new paths for daily discovery. Both ends of a move count. Review has no checks. Supplied manual or unknown paths block the selection. Daily T3 is incomplete until explicit host regression. A deferred adapter is partial. |
| [Host](../../tools/builder/host.py) | Five rules cover page boundaries, crate edges, colours, links and the example. No Node means a skipped example. Full adds four Python suites, formatting, lint, workspace tests, replay, programs, CLI, live Rust pages, jobs, bridge, database and host builds. |
| [Builder](../../tools/builder/src/main.rs) and [scenarios](../../tools/builder/lab.py) | Builder exposes daily and full checks. The separate lab has its own target directory and feature. Full lab work already calls host regression. A second manual full run on unchanged inputs repeats work. |

No CI workflow was found in the tracked tree. The recorded caller can be CI, but that does not establish an external job or schedule. The root Cargo workspace excludes the Builder adapter sources. The four native build targets in `tools/builder/config/targets.json` describe build choices, not four test tiers.

## Inventory

Counts are declarations in tracked files. Platform conditions, ignored helpers, child processes, loops and replay prerequisites change what actually runs. A test declaration is not a count of distinct failure modes.

| Area | Source count | Important coverage |
|---|---:|---|
| Engine | 251 Rust tests in 56 files | 248 under `src`, three in `tests/whole_way.rs`. Three ignored helper entry points run under specific parents. Scheduler includes a 10,000-queue check. |
| CLI and shared | 37 in 9 files and 7 in 4 files | Arguments, output, watch cursors, startup, connection and update handling. |
| Pages | 98 in 23 files | 86 library cases, 11 window integration cases, one ignored live case. The latter needs real local programs with synthetic replay. |
| Windows | 6 in 4 Rust files | Two change cases, two snapshot cases, visibility and generated types. No separate JavaScript test script in the package. |
| Mac | No Swift test target in `Package.swift` | Focused syntax parsing, Swift build, generated bindings and separate visual checks serve different purposes. |
| Builder | 9 Rust tests in 3 files | Build dispatch and recipes need the separate adapter verification. |
| Python | 43 unit methods plus 12 jobs and bridge methods | Workflow 17, history 14, scenarios 7, package 5, jobs 6 and bridge 6. Two bridge methods only check folder guards. A function such as `host.test_env` is not a test. |

The total is 408 Rust declarations in 99 files and 55 Python test methods in six scripts. Other checks include `by_command`, database queries, scenario groups, local solver comparisons, the restart probe, app inspection and measurements. They are outside those counts.

## Current selection and cost

[Reproduction](verification.md#reproduction) uses the current selector for one path at a time and for first-parent changes. A request for the last 60 commits yields only 30 at this revision, including the root. The blocked column takes precedence over tier. No path was executed.

| Input | T0 review | T1 | T2 | T3 request | Blocked | Total |
|---|---:|---:|---:|---:|---:|---:|
| Tracked paths | 32 | 280 | 153 | 30 | 9 | 504 |
| First-parent changes | 0 | 8 | 10 | 7 | 5 | 30 |

- All nine blocked current paths are manual. None are unknown. All five blocked changes contain manual inputs. Two also contain paths from an older layout. Do not add obsolete mappings just to improve this replay.
- The 433 T1 and T2 paths select 789 check names, including 415 Cargo entries and 12 deferred adapters. Only 44 paths prefer Quick. The 18 comparable changes select 93 names, including 40 Cargo entries and five deferred adapters. None prefer Quick. Names include inspections and deferred work, so these totals are not process counts.
- Grouping by package and test target within each of those 18 plans gives a theoretical 26 Cargo invocations instead of 40. Three changes account for the entire difference, with 1, 6 and 7 extra invocations. This assumes the current filters and environment. Replay isolation, new coverage and per-filter validation can change the result.
- A separate sample of 24 included Rust test files currently selects 44 named checks. Four scheduler leaves each select one check. Six operations, four file and ten Queen leaves each also select a consumer. Removing only those 20 extra consumers on proven test-only edits would leave 24 selections. This estimate overlaps the path inventory and must not be added to the commit estimate.

The local project summaries under `tools/testing/running-history` covered 27 and 29 December. All 21 were on macOS. Of 18 focused records, 15 passed, one failed and two were partial. Three other passes lacked a stage. The corresponding project build history had no records. No private diagnostics were read.

| Passed focused observations | Samples | Minimum | Median | Maximum |
|---|---:|---:|---:|---:|
| Whole run | 15 | 166 ms | 1,178 ms | 13,857 ms |
| Workflow step | 13 | 61 ms | 117 ms | 586 ms |
| History step | 10 | 101 ms | 1,433.5 ms | 2,732 ms |
| Scenario unit step | 2 | 89 ms | 136.5 ms | 184 ms |
| Links step | 2 | 204 ms | 210 ms | 216 ms |

One 13,857 ms run included Queen at 5,292 ms, files at 2,860 ms, window at 2,133 ms, operations at 493 ms and schedule at 1,545 ms. Each is a single observation. Compilation, cache state and queue waiting cannot be separated from these totals. There is no local sample here for Windows, full host work or the lab. The [guide](../../docs/testing.md) budgets about 1–2 minutes for T3 and 15–30 minutes for T4. Those are estimates. No speedup has been measured.

## Findings and disposition

### A. Cases that appear to pass or miss their intended target

1. [Focused Cargo](../../tools/builder/test.py) uses a clean environment. The [result parser](../../tools/builder/diagnostics.py) counts reported passes. In [gateway tests](../../backend/engine/src/gateway/tests.rs) lines 107, 175 and 262, no replay home returns success before any behavior assertion. The three `gateway` paths also select `whole-way`, which covers settings across restart, watch delivery and refusal of a second engine. It does not transfer a file. Losing an unacknowledged result could go undetected.
2. Of 23 engine tests named `replay_*`, 18 return early without replay. They cover workers (7), submission (4), gateway (3), execution (2), engine sizing (1) and shared doors (1). Five ordinary checks also match the host's second `::replay_` run. They check mapping, production separation, cursor atomicity, replay isolation and scheduling. Split by prerequisite. Keep the five in ordinary Rust tests once. Require all requested replay cases to exercise their bodies. The ignored child entry points must stay private to their owners.
3. [Jobs](../../tools/testing/modules/page-jobs/suite.json) and [Projects](../../tools/testing/modules/page-projects/suite.json) select `window`, the integration binary. The tests for independent Jobs selection, filtering and repeated Projects navigation live in [the library](../../backend/pages/src/window.rs) starting at line 645. Include them. Add a case where project history and visible rows overlap, a disconnected run is last seen and a filter changes the selected project. Current navigation assertions alone do not protect those totals.
4. `tools/builder/plan.py` replaces the entire selection at T3. A recipe plus schema change can lose the adapter obligation and its gap. A mixed platform selection can succeed on one host without exercising its other native consumer. Explicit `--paths ... --node release` preserves path reasons. Bare `--full` supplies no paths. Keep a record of the original scope through escalation.
5. `tools/check_jobs.py`, `tools/check_bridge.py`, `backend/engine/database/check.py`, `frontend/mac/build.sh` and `frontend/windows/package.json` map to history and workflow. Doubles can check recording without exercising changed job assertions, SQL or actual compilers. Changes to lab Rust sources select Python only. `docs/agents/TipSweep.java` selects links and scenario units despite being embedded in Rust tests and copied by replay clients. Keep the extra obligations visible and separate from permission to run them.

### B. Repeated work worth removing

- [Runner execution](../../tools/builder/test.py) creates a fresh Cargo process per check. For example, files and operations use the same engine binary. Group compatible filters once if each can still be proven to run. A single passing neighbor cannot cover an empty filter. Keep independent test environments where cases rely on separate roots or process state.
- `include!` preserves old Rust test names. A filter built from `tests/zoom.rs` can miss both zoom cases. Use the owning module first. Only narrow further with an actual case list. Test edits can skip unrelated consumers. Production scale changes must retain idle-time compression and timeline alignment.
- [Job setup](../../tools/check_jobs.py) and [bridge setup](../../tools/check_bridge.py) each copy three programs and construct a restricted environment. Ten process cases imply 30 file copies at setup in a successful full pass. Share setup code first. Measure before sharing binaries. Never share mutable homes, project contents, queues or helper routes.
- The Mac host runs `cargo build` for default backend members before [build.sh](../../frontend/mac/build.sh) asks Cargo for the engine again. It may already be fresh. Keep standalone builds self-contained. Share proof of the exact artifact only if it saves time. On Windows `vite:build` already checks TypeScript. The later [contract test](../../frontend/windows/src-tauri/tests/contract.rs) can rewrite its input and fail. Put a read-only contract comparison before the consumer and keep regeneration explicit.
- [Colours](../../tools/builder/host.py) checks exact generated output and then reparses generated values. The second check can catch a generator bug even after regeneration. Keep an independent cross-platform comparison and file-kind hue checks. Limit routine checks on unrelated CSS only after tracing their inputs.

### C. Similar cases with independent value

Keep the output parser's blank, truncated and transparent picture cases. The worker also verifies zero exit with faulty output, retained logs and partial models. The CLI's missing-marker test then checks failed status, cleaning, restart, undo and byte recovery. Removing a layer would let distinct errors through. Keep direct and helper watch reconnects, failure before acknowledgement, stale drag targets, ownership over cleanup, live page updates during a large batch and native visibility on both hide paths.

[Testing guidance](../../docs/testing.md) still describes three jobs cases and four visual pages. There are six jobs methods and five approved pages. Projects has no visual row. Guidance also calls for full checks after page changes while daily selection is focused. Reconcile these instructions after the missing routes are fixed. Keep the [current policy](../../AGENTS.md) until an implementation is accepted.
