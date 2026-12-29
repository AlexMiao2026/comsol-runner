# COMSOL Runner test reduction plan

29 December 2026 · Proposed only · [Audit](audit.md) · [Acceptance matrix](verification.md) · [Current guide](../../docs/testing.md)

**Goal.** Show that the right cases ran once for each changed behavior and its affected consumers. Avoid work that repeats the same check with the same inputs. The count of deleted tests is not a target. Preserve the five pages, public commands, storage and transfer rules, and the separation between the normal queue and test work.

```text
P0 reference -> P1 truthful results -> P2 complete routes
                                         |
                         +---------------+---------------+
                         |               |               |
                     P3 Cargo        P4 clients       P5 desktop
                         |               |               |
                         +---------------+---------------+
                                         |
                          P6 host and lab -> P7 guide -> P8 decision
```

P0 through P2 come first. Keep changes to shared files in one sequence. Compare each proposed reduction against the repaired routes, so a missing check can never count as saved work. Keep each accepted change independently reversible.

## P0 · Record the reference

1. Use the [reproduction](verification.md#reproduction) on the pinned revision and on the proposed selector. Keep one row per changed path or commit with reasons, tier, required hosts, deferred work, checks and command groups. Record unknown paths and both ends of renames.
2. Map the existing Rust filters to the names reported by their actual target on each available platform at the next authorized run. Include ignored children, feature requirements and the exact consumer. Map Python methods separately from driver functions. Start with gateway, Jobs, Projects, zoom, moves, cleaning and seeded queues.
3. Keep the original 30-change replay separate from new targeted examples and the current tracked tree. Use existing recent summaries only as context. Gather comparable elapsed times only when there is a specific cost question.

**Check and exit.** V01–V03 reproduce the inventory or explain every difference. Record the input revision and clean or dirty scope. **Rollback.** Correct the reference and repeat the comparison before changing selection.

## P1 · Stop counting skipped behavior as a pass

1. In the engine tests listed in [finding A](audit.md), mark only the 18 cases requiring a replay program as explicitly ignored in ordinary runs. Keep their case names. Replace early success in those bodies with a required, validated replay home. Invalid or missing replay must fail before any launch. Keep the five ordinary `replay_*` checks enabled in ordinary Cargo.
2. In `tools/builder/host.py`, run only ignored replay cases with the matching prefix, private home and validated freshly built replay program. Never run every ignored engine case. The worker measurement, timeout and process helpers belong to their parent tests. The ignored page test has its own command and binary requirements.
3. In `tools/builder/plan.py` and `test.py`, make a gateway request show its replay prerequisite and remain incomplete without that proof. Reuse explicit host regression until a reviewed isolated replay check exists. Do not start a build in a daily test-only request. Track replay dependencies of the other five affected areas as distinct gaps where relevant.
4. Extend `diagnostics.py` and `checks.py` so each requested filter has positive evidence from its target. Require matching live and replay cases even on exit zero. Distinguish expected ignored helpers from missing requested work. Preserve the first failure, cancellation, diagnostic reference and parent history.

**Check and exit.** V04–V08 distinguish an empty or ignored match from a genuine pass. A full review of 23 baseline names accounts for each once. **Rollback.** Split back into individual commands if attribution fails. Keep incomplete status and mandatory replay validation.

## P2 · Restore missing consumers and preserve escalation

1. In `tools/testing/modules/page-{jobs,projects}/suite.json` and `tools/builder/plan.py`, add the Rust library's `window::` tests alongside the existing integration check. Use the existing `pages` check until a verified library filter is ready. Make the unfiltered library absorb that filter. Retain `--test window` independently.
2. Extend the nearest cases in `backend/pages/src/window.rs` or the owning page module for project totals, offline rows, filter changes and selection. Exercise Jobs selection across Queen changes. Connect changes in queue selection and file scope to those consumers. Page boundaries still go through the frame.
3. Preserve obligations before the T3 replacement. Identify what `host.project` actually covers on the current platform. Keep adapter verification, required native checks on the other platform, missing dependencies and separately approved work visible. Preserve supplied manual and unknown blockers. A scope-free full run cannot certify an omitted path list.
4. Map edits to `tools/check_jobs.py`, `tools/check_bridge.py`, `docs/agents/TipSweep.java`, lab sources and database driver to the changed behavior as well as recording checks. Identify which need prepared programs, a test feature or a separate host. Do not infer solver permission from a fixture change.
5. Extend `tools/builder/test_plan.py` and update `tools/builder/config/workloads.json` with any new check. Keep executable commands in the runner. Preserve the distinction between modules and individual checks.

**Check and exit.** V09–V14 prove the relevant test names and retained obligations for single and mixed paths. **Rollback.** Use the broader library or host plus explicit outstanding obligations on any uncertain route.

## P3 · Reduce Cargo launches and test-only fan-out

1. Group focused filters in `test.py` only for the same package, binary or library, profile, features, lock policy, environment and isolation requirements. Use one Cargo invocation with multiple filters for files and operations, for example. Never merge a unit target with `whole_way`, replay with ordinary Rust or the window binary with the library. Deduplicate a matching case without losing its reasons.
2. Compare individual and grouped case sets. Map a filtered case to the correct module, including overlapping substrings. Keep failure identity and report the physical duration once. If output cannot establish coverage per filter, keep separate invocations. Avoid adding a fresh listing pass to every small run.
3. Give the four included `schedule/tests/*.rs`, six `operations/tests/*.rs`, four `files/work_tests/*.rs` and ten Queen test leaves precise test-only routes. Start by dropping the unrelated integration launch on the 20 leaves that have one. Keep the owning suite. Tighten to real case names only where evidence and time justify it. `include!` does not create a module named after the file.
4. Shared test fixtures, changes to the include list, removals and renames require all affected cases. Product edits keep their consumers. Keep the seeded scheduler check for changed ordering, capacity, forecast or Cutoff. Keep T3 on real cleanup, schema and recovery risks.

**Check and exit.** V15–V19 compare grouped cases and independent cases. Report the 40-to-26 estimate separately from the actual repaired comparison. **Rollback.** Disable an unsafe grouping or leaf rule independently. Restore the parent suite and its consumers.

## P4 · Share client preparation without sharing mutable state

1. Extract the duplicated three-program copy and restricted environment creation in `tools/check_jobs.py` and `tools/check_bridge.py` into a small local helper. Map the helper to both consumers. Keep distinct projects, queues, helper roots and per-case cleanup. Only the queue receives the helper mapping. Refuse a missing executable before starting anything.
2. Keep the two `BridgeFolders` checks available without a lab build. Select watch restart, concurrent submissions, helper lifecycle or transfer checks by changed behavior when the required local programs have been prepared. A direct watch cannot prove helper reconnect. A local fetch cannot prove acknowledgement across a broken link.
3. Retain the six jobs methods and four process bridge methods for full host work. Reuse an immutable program set only if repeated copying has measured cost and path isolation, independent process shutdown and replacement safety hold on both platforms. Never share the database or writable project files.
4. Keep parser edge cases, the worker's seven failure rows and the CLI's partial-model lifecycle separate. Only merge assertions when the same input, state transition and failure are covered through the same boundary.

**Check and exit.** V20–V23 prove isolation, concurrency and recovery. **Rollback.** Revert to fresh per-case copies and the full affected client suite if identities, file contents or process cleanup differ.

## P5 · Check native contracts before native consumers

1. Separate deliberate regeneration from comparison in `frontend/windows/src-tauri/tests/contract.rs`. Compare generated declarations in memory on verification. Provide one explicit refresh path using the same generator. Review the generated diff before consumer checks. Update references in the generated header, architecture guide and testing guide together.
2. Check the Windows contract before TypeScript and Vite when the page wire types change. Retain only one equivalent TypeScript check for the same inputs since `tools/builder/windows.mjs` already runs it in `vite:build`. Keep the Tauri snapshot, change and visibility cases. A standalone TypeScript edit still gets its focused check.
3. Keep Swift syntax checks on changed files. A deleted file, changed target, bridge or public type requires the affected native build. Preserve the comparison before replacing Swift outputs in `frontend/mac/build.sh`. Investigate the repeated engine request only with exact profile, platform, feature, deployment target and artifact proof. Preserve standalone behavior.
4. Restrict colour comparisons on unrelated styles only after checking file-kind hues, tokens, design inputs and independent generated-value comparisons. Keep page separation and report visual coverage separately. Include Projects when reviewing all five pages.

**Check and exit.** V24–V28 require native evidence for the affected host. **Rollback.** Keep full host checks if a narrower command misses a binding, visibility or generation failure. Hold the platform decision when its host is unavailable.

## P6 · Keep host, lab and performance work separate

1. In `tools/builder/host.py`, retain one rules pass per full run. Do not precede it with identical rules, focused checks or a second build solely for handoff. Do not subtract a focused check unless the full run actually contains its cases on this platform.
2. In `backend/engine/database/check.py`, distinguish integrity, interrupted writes, cleanup undo and plan assertions from timing output. Reuse one populated database within a compatible check. Keep fresh state for recovery. Preserve the full 12,000-job workload and report timing overruns explicitly. A successful exit cannot sign off the 50 ms query budget.
3. Keep `tools/builder/lab.py` full mode's required project step. Avoid scheduling a second identical T3 just before it. Ordinary host binaries cannot replace the separate lab build. Run only the relevant local group for an approved group-specific change. Retain full, remote and overnight boundaries and their distinct evidence.
4. Keep history and workflow checks for shared launchers. For a change confined to one test script, remove a paired check only after showing it cannot detect a distinct recording or selection failure.

**Check and exit.** V29–V32 verify prerequisites, lab modes, database results and records. **Rollback.** Restore separate setup and full affected checks if state leaks, a required phase disappears or a parent hides a failure.

## P7 · Update the guide and evidence rules

1. Align `docs/testing.md`, `docs/scenarios.md`, `ARCHITECTURE.md` and affected launch instructions with accepted routes. Explain when a page edit needs library, window, replay or native proof. Replace the old three-case summary and add Projects to the visual table. Distinguish the T4 local replay from the older level for real runs.
2. Keep the project planner as the single source of scope. Maintain the adapter inventory and workload declarations. Confirm the external Builder command only for changes to the adapter. No new CI service, persistent results cache or second scheduler is needed.
3. Use the [evidence rules](verification.md#verification-workflow) for edit, commit and push. Record skipped or deferred work explicitly. Do not publish private logs or actual queue information.

**Check and exit.** V33–V34 match prose, planner examples and actual entry points. **Rollback.** Remove instructions for unaccepted shortcuts and keep documented broad coverage.

## P8 · Accept changes independently

1. Replay the original inputs and the new cases. Explain every changed route, removed launch and newly required consumer. Separate corrections, reductions and still-blocked work. Compare matched timings only for claims about performance.
2. Review the numbered matrix, record evidence by phase and host, and retain the existing broader check for any unresolved case. Require a real failure example for every deleted assertion. Keep high-risk regression, native release work and separate approvals intact.
3. Report observed commands, executed cases, duration, evidence reused and gaps. A reduction in launches is useful even when timing is inconclusive. No blanket speedup claim follows.

**Check and exit.** V35–V36 close each proposal independently. **Rollback.** Undo only the affected optimization, repeat the smallest impacted verification and preserve the coverage repairs.
