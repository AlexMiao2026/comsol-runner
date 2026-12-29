# COMSOL Runner acceptance matrix and evidence

29 December 2026 · [Audit](audit.md) · [Execution plan](plan.md) · [Current testing guide](../../docs/testing.md)

**Status.** The source inventory, path replay and local summary review are complete. All proposed implementation and execution checks are pending. The rows below describe proof to collect when making changes. They do not require 36 new tests.

## Reproduction

Run from the project root with the selector revision being evaluated. The fixed reference supplies the input paths for both comparisons. Use the candidate tree as a second inventory to catch added paths. The script reads Git and calls the pure planner. It does not enter Builder, start a process under test or check out a different revision. The tracked paths at this reference have simple file names.

```sh
python3 -B - <<'PY'
import collections, subprocess, sys
sys.path.insert(0, "tools")
from builder.plan import plan, CARGO
ref = "43db6529f77959cd0b1624defa5e7b4cf359fa97"
def git(*args):
    return subprocess.check_output(["git", *args]).decode()
def records():
    for path in git("ls-tree", "-r", "--name-only", ref).splitlines():
        yield "file", [path]
    for rev in git("rev-list", "--first-parent", "-60", ref).splitlines():
        pair = git("rev-list", "--parents", "-1", rev).split()
        diff = [pair[1], rev] if len(pair) > 1 else ["--root", rev]
        yield "commit", git("diff-tree", "-r", "--no-commit-id", "--no-renames",
                            "--name-only", *diff).splitlines()
counts = collections.Counter()
bundles = collections.Counter()
for kind, paths in records():
    r = plan(paths)
    checks = r["checks"]
    category = "blocked" if r["unknown"] or r["manual"] else r["tier"]
    counts[kind, category] += 1
    bundles[kind, category, tuple(checks)] += 1
    if category in ("T1", "T2"):
        counts[kind, "checks"] += len(checks)
        counts[kind, "cargo"] += sum(n in CARGO for n in checks)
        counts[kind, "quick"] += r["execution"]["preferredMode"] == "quick"
        targets = []
        for name in checks:
            if name in CARGO:
                args = CARGO[name]
                targets.append(tuple(args[:args.index("--")] if "--" in args else args))
        counts[kind, "groups"] += len(set(targets))
        counts[kind, "adapter"] += "adapter" in checks
print(counts)
for key, count in sorted(bundles.items()):
    print(key, count)
PY
```

The reference has 504 files and 30 first-parent changes. The T1 and T2 commit totals should be 93 check names, 40 Cargo selections, 26 distinct package and target groups within plans, five deferred adapter selections and zero Quick preferences. At most 14 of the original 40 launches could be removed by this grouping alone. The actual savings depend on isolation and case attribution. Record the actual commands separately. For a changed selector, compare reasons, unknowns, manual paths, obligations and actual case sets in addition to those counts.

Count Rust declarations by matching lines starting with optional whitespace and `#[test]` in tracked Rust files. Separate files under `tools/builder/src` from the root workspace. Count Python `test_*` methods in `tools/builder/test_plan.py`, `tools/test_check_history.py`, `tools/test_package_helper.py`, `tools/test_scenarios.py`, `tools/check_jobs.py` and `tools/check_bridge.py`. Review the replay guards in source. Confirm runnable names from actual test targets during implementation.

For the historical sample, use only project testing summaries for 27 and 29 December 2026 available at audit time. Group by host, stage and status. Use `durationMs` for whole runs and each step separately. The table includes only passed focused records. Exclude parent and mirror duplicates. Later records may change this sample. Do not inspect or publish private logs to reproduce these counts.

## Gate matrix

Use a disposable synthetic fixture for each failure example. Where a row calls for a negative check, keep the product and all real queues unchanged. Inject faults only in a test fixture or a temporary local copy. Preserve the old broader selection when the required evidence is unavailable.

| ID | Scope and example | Required evidence |
|---|---|---|
| V01 | P0 · Pinned paths and history | The two tier rows match the audit. All nine current manual inputs are explained. The two changes with old paths stay visible. |
| V02 | P0 · Source counts | Reconcile 408 Rust declarations and 55 Python methods with host conditions, ignored helpers and driver-only checks. Each selected target identifies its owner. |
| V03 | P0 · Modes and scope | Staged, unstaged, deleted, moved and new paths form one union. Review has no executed tests. Quick, Standard and Direct keep the same obligations. Overrides do not unlock a blocked path. |
| V04 | P1 · Gateway without replay | A focused gateway request cannot claim three exercised passes. A missing program, invalid home or stale artifact cannot reach a solver or the normal queue. |
| V05 | P1 · Gateway with isolated replay | All three gateway bodies run. Edits after capture preserve the original bytes. Restoration checks the matching source. A failed receipt keeps results available. |
| V06 | P1 · Engine replay split | Account for 18 baseline guarded names in the replay pass and five ordinary names once in standard tests. No helper-only process is started by the replay filter. Account for later additions separately. |
| V07 | P1 · Failed prerequisite | A failed replay build blocks dependent replay, pages, jobs and bridge work. A missing live test or empty replay target fails verification even on process exit zero. Independent failures remain visible. |
| V08 | P1 · Diagnostics | Inject zero matches beside one pass, a failing child, cancellation and a skipped dependency. Reject false passes. Preserve first failure, stop on cancellation, keep both streams and one parent record. |
| V09 | P2 · Jobs and Projects paths | Each source change includes its actual library cases in `src/window.rs` and the independent integration target. A broader library run covers the filtered cases once. |
| V10 | P2 · Frame and project counts | A Queen selection survives Jobs filtering. Repeating project navigation scopes both queue and files. Aggregate history and visible rows do not double count. Last-seen work stays out of running totals. Changing the selected project resets its run mode. |
| V11 | P2 · Shared message plus page input | Shared, engine integration, CLI, pages and window consumers remain. When a wire field changes, the two native consumers remain required. No duplicate page library filter. |
| V12 | P2 · Schema plus adapter plus native edit | T3 includes host checks and explicitly retains adapter verification and outstanding native work. `--node release` with an unknown or manual path still blocks. A bare full run is recorded with its actual scope. |
| V13 | P2 · Runner and Java fixture edits | Editing an assertion in a client script calls for that client. Changing the sample script calls for affected sizing, submission and replay clients. History doubles alone cannot close either change. |
| V14 | P2 · Lab sources and database driver | A lab-only Rust change retains the feature build obligation. A database driver change retains affected SQL checks. Neither request starts a real solve, remote session or performance run. |
| V15 | P3 · Compatible engine filters | Compare actual case names for files and operations separately and grouped. Require an equal union, positive coverage per filter, one physical duration and traceable failure ownership. |
| V16 | P3 · Incompatible or ambiguous filters | Library, binary, integration and replay targets stay distinct. Reject a misspelled filter even when another passes. Keep separate calls when case attribution or isolation is uncertain. |
| V17 | P3 · Included leaves | Check all 24 leaves. Exercise both zoom cases, five moves cases and four cleaning cases on their own edits. An edit to a parent fixture still selects all tests using it. A removed leaf cannot silently select zero. |
| V18 | P3 · Production behavior | Changing capacity or forecast retains seeded queues and relevant limits. Changing scale retains compressed gaps, tiny runs and restored zoom. Changing a move target after preview refuses the drop. |
| V19 | P3 · Destructive paths | A real `files/clean.rs` or schema edit still requires explicit host regression. Wrong ownership, a changed file, a sibling path or a different run invalidates the old preview. Undo restores the intended bytes. |
| V20 | P4 · Client setup | A missing executable stops before the first engine. Each case has a unique empty home and independent writable files. Only the queue has a helper mapping and database. A failed setup leaves no child. |
| V21 | P4 · Direct and helper watches | A saved cursor survives direct restart. A helper reconnect preserves both pause transitions. Stale, duplicate and lost receipts neither repeat a launch nor discard an unacknowledged result. |
| V22 | P4 · Concurrent submission and transfer | Both clients see 33 distinct paused submissions without a solve. Full preparation capacity refuses excess work while pause responds. A fetch conflict preserves existing bytes. Successful transfer matches source hashes. |
| V23 | P4 · Failed output and recovery | A transparent blank or truncated image is rejected. A zero exit without the marker still fails. The partial model survives cleaning, restart and undo. A running job finishes in a single attempt across restart. |
| V24 | P5 · Windows generated contract | Change one synthetic field or remove the generated file. Verification fails before a stale consumer can be accepted and leaves tracked files unchanged. Explicit generation fixes the diff. TypeScript catches incompatible consumers. |
| V25 | P5 · Windows app | Check one TypeScript pass for a matching Vite build. Keep index removal versus replacement, intact large views, time-only changes and both visibility conditions covered. A standalone edit still checks types. |
| V26 | P5 · Mac app | A syntax error fails the focused parse. A missing symbol across modules or a deleted source needs compilation. Build the affected bindings and app when required. A profile or target mismatch prevents artifact reuse. |
| V27 | P5 · Design and tokens | Changing a generated value, swapping file-kind hues, introducing a cross-page import or changing the example without updating its snapshot is detected. Missing Node leaves the example unverified. |
| V28 | P5 · Separate visual review | When authorized, review affected pages at ordinary and minimum widths on the required host. Include Projects filtering, storage, run mode and navigation. Preserve readable controls, at least 11 px text and 4.5 to 1 contrast. |
| V29 | P6 · Host and database | One rules pass in full. Invalid rows, incorrect query plans, interrupted writes and failed undo remain detectable. Keep 12,000 jobs for full coverage. Report any repeated-query sample above 50 ms separately from startup and functional status. |
| V30 | P6 · Local lab | A group-only run stays within its selected group and applicable pressure checks. For an approved complete local replay, verify 48 jobs, 54 attempts, 42 successes, four expected failures and two stops. No evidence of solver numerics follows. |
| V31 | P6 · Full lab | The required project step runs once and its failure fails the parent. Preserve the separate feature build, repeat seed, boundary, pressure and soak phases where required. No implicit remote or real solver work. |
| V32 | P6 · History and adapter | A nested command has one owning record. Missing caller fails before execution. Help and plans write none. A deferred adapter stays partial until verified separately. Check workload declarations and generated target inventory. |
| V33 | P7 · Guide examples | Compare examples with planner output, five approved pages, six jobs cases and two different meanings of level and tier. Confirm links and remove instructions to repeat unchanged checks. |
| V34 | P7 · Evidence reuse | An unchanged edit at commit and push reuses its proof. A changed dependency, generated contract, fixture, host or feature invalidates only the affected proof. Failed, partial or deferred steps never become passing evidence. |
| V35 | P8 · Coverage comparison | Explain each baseline and candidate difference. Separate missing coverage repaired, unnecessary work removed and blocked inputs. No required case is lost, duplicated or credited to the wrong host. |
| V36 | P8 · Acceptance and rollback | Keep each change only with matching scope and evidence. Record commands, cases, duration, remaining gaps and any restored broader rule. Recheck the affected route after rollback. |

## Verification workflow

1. Preview from the project root with `python3 -B tools/builder/test.py plan --paths <files> --json`. On Windows use `py -3 -B`. Check reasons, tier, gaps, blocked inputs, expected case names, native hosts and required approvals. Plans do not run tests.
2. Follow the [current project workflow](../../docs/testing.md#daily-selection) for actual work. Set `RUN_HISTORY_SOURCE` to the actual caller. Replace `plan` with `run` for the reviewed scope once. Use a fresh empty test home for each engine case. Use the same test environment for every related client and stop command. No normal queue or real user data.
3. For required registered builds use Builder after catalog and plan review. Keep explicit host regression, adapter verification, local lab, native inspection, installation, real solves, measurements and remote activity distinct. Follow the [scenario guide](../../docs/scenarios.md) only for authorized modes. Do not expand a daily run to obtain a cleaner status.
4. Preserve the run ID, exit status, actual case names, prior evidence reused and each gap. Link evidence privately. Reuse a pass only when the relevant sources, shared fixtures, dependencies, generated artifacts, selected cases, host, features, profile and environment match. An unchanged commit or handoff does not require another run. Recheck the part invalidated by a later edit.
5. For a grouped request, match actual child results to logical owners. Charge elapsed time to each process once. Separate a blocked prerequisite from a failed assertion. An incomplete platform cannot inherit proof from another one.

## Measurement protocol

Compare the same fixed input on the same quiet platform with the same toolchain, target, profile, cache state, feature set and queue allocation. Keep cold and warm runs separate. Finish other builds and tests first. Measure only with approval. For small changes prefer existing comparable history. If a timing claim needs new data, alternate the original and candidate in matched pairs. Report sample count, median, range and outliers. Separate queue wait, setup, compile, actual tests and cleanup when available. Report unknown components as unknown.

Use physical launches, case sets and setup copies to explain a difference. Count a repaired gap as added coverage even when it costs more. Reject an optimization if it hides a failure, weakens isolation, changes required host coverage or delays unrelated work without a clear benefit. If timing is inconclusive, report only the verified structural change.

## Execution ledger

| Phase | Evidence at audit time | Next decision |
|---|---|---|
| P0 | Source inventory, Git paths, pure planner and 21 historical summaries reviewed | Confirm executable names on the affected platforms during implementation. |
| P1–P2 | Source gaps identified | Require V04–V14 before accepting narrower routes. |
| P3–P5 | Group counts and affected inputs only | Compare real case sets, isolation and platform evidence independently. |
| P6–P7 | Existing workflow and guide reviewed | Confirm accepted behavior and instructions match. |
| P8 | Pending | Record each accepted or restored rule with its evidence and remaining gaps. |

## Execution results

29 December 2026, macOS host, one working tree. Details of P0 are in [reference.md](reference.md).

| Phase | Done | Evidence | Open |
|---|---|---|---|
| P0 | Audit totals reproduced on the pinned revision | Selector and listing runs `run-84d5ad5b…`, `run-06843d05…` | Windows test names not listed |
| P1 | 18 replay cases ignored and failing without replay. Host runs them with 7 prefixes and a guard for unlisted ones. Per-filter evidence. Gateway selects deferred `replay` | 18 of 18 replay cases passed in the full run | — |
| P2 | `page-frame` (`window::`, 9 cases) for all pages. New Jobs and Projects cases, each shown to fail on a real defect. T3 keeps `retained`. Client, database, lab and sample script routes | `test_plan.py` 26 tests | Lab feature build stays a gap |
| P3 | Compatible Cargo filters share one process. Test-only leaf routes | Grouped `files operations` matched the 48 separate case names | No timing claim |
| P4 | Shared client setup in `tools/check_clients.py` | Jobs 6 and bridge 6 passed on both hosts | — |
| P5 | Windows contract only compares, refresh is explicit. Package test before `vite:build` | Windows: unchanged file passes, a changed field and a missing file fail without writing, refresh restores the tracked file, `npm run check` passes | — |
| P6 | Database prints functional and timing results separately. Focused `database` check. One rules pass. Lab project step once | Database run `run-ec300cc6…` | Timing overrun still exits 0 by design |
| P7 | Testing guide, scenarios and architecture updated | Links check clean | — |
| P8 | Independent review: no high findings; four fixed, stdout parsing left as a known limit | Mac full host regression `run-38059745997d4ef6aa694f03631a6c7c` passed in about 2.5 min. Builder `verify comsolrunner` passed. Windows full host regression passed 22 of 24 steps; the two failures were test faults, fixed and rerun alone (`run-0b61320a…`, sizing case 10 of 10 `run-10bab83f…`) | Windows full run not repeated after the fix. On Windows the sizing replay case needs about 12 GB of free commit |

Follow-up: `.cargo/config.toml` gives every Cargo command `MACOSX_DEPLOYMENT_TARGET=15.0`. Before, the host build and `frontend/mac/build.sh` rebuilt SQLite, rusqlite and the engine for each other and the host engine had minos 11.0. Now both stay fresh and the engine has minos 15.0. Mac full host regression `run-8b4891479ee64370b62e711da3ade1f7` passed; its `mac` step took 3.8 s instead of 19.5 s in the earlier run. The path routes to host regression. Windows ignores the value and was not rerun.
