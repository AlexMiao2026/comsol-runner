# P0 reference: what the tests are before the changes

29 December 2026 · [Plan](plan.md) · [Audit](audit.md) · [Acceptance matrix](verification.md) · rows V01–V03

## Input and scope

- Input revision: `43db6529f77959cd0b1624defa5e7b4cf359fa97`. Host: macOS. No Windows names were listed.
- Path replay, source counts and selector tests used a copy made with `git archive` of that revision. Clean input.
- At the start the checkout had only the untracked plan folder. **Test names were listed from the shared checkout
  while other workers edited it (dirty).** Every listed name matches a test function in the pinned sources,
  no name is extra, and the two ignored engine helpers are the two that the pinned sources give on macOS.
- Listing run `run-06843d05268f4a3a9753d9d5afa3d64d` (`--list` only, no test body ran). Pinned
  `test_plan.py`: `run-84d5ad5b16d546eebfa768fecb61420e`, 17 passed.

## V01: path and history replay

The [reproduction](verification.md#reproduction) matches the audit exactly. No total differs.

| Input | T0 | T1 | T2 | T3 | Blocked | Total |
|---|---:|---:|---:|---:|---:|---:|
| Tracked paths | 32 | 280 | 153 | 30 | 9 | 504 |
| First-parent changes | 0 | 8 | 10 | 7 | 5 | 30 |

| Sum over T1 and T2 | Names | Cargo | Groups | Adapter | Quick |
|---|---:|---:|---:|---:|---:|
| 18 changes | 93 | 40 | 26 | 5 | 0 |
| 433 paths | 789 | 415 | 409 | 12 | 44 |

- A request for 60 commits gives 30 because the history has only 30 first-parent commits.
- The 14 launches above the groups come from `d6a49c2` (9 to 3), `6b5c6f9` (14 to 7) and `f8d8c53` (6 to 5).
- The nine blocked paths are all manual, none unknown: `backend/engine/src/restart_probe.rs` (real solve),
  `research/measure_alarms.py` and `measure_history.py` (private logs), `research/memory_cases.py` and
  `memory_request.py` (real solves), `tools/desktop/{Energy.cs,page.mjs,sample.m,sample.ps1}` (measurement).
- The five blocked changes are `b2da578`, `53457eb`, `576408f`, `928ebcf`, `9ea8c85`. All have manual inputs.
  The last two also have old paths (`database/`, `engine/`, `ui/`) that the selector reports as unknown.

## V02: source counts

408 Rust declarations in 99 files and 55 Python methods. Both match the audit.

| Target (owner check) | Declared | Listed on macOS | Ignored | Difference |
|---|---:|---:|---:|---|
| engine `--lib` (`schedule`, `memory`, `relay`, `runs`) | | 84 | 1 | |
| engine `--bin` (the other engine filters) | | 158 | 1 | |
| engine `--test whole_way` (`whole-way`) | | 3 | 0 | |
| engine total | 251 | 245 | 2 | 6 Windows only |
| pages `--lib` (`pages`, `page-*`) | | 86 | 0 | |
| pages `--test window` (`window`) | | 11 | 0 | |
| pages `--test live` (host regression only) | | 1 | 1 | needs built programs and replay |
| shared `--lib` (`shared`) | 7 | 7 | 0 | |
| CLI `--bin comsolq` (`cli`) | 37 | 37 | 0 | |
| Windows app (host regression on Windows) | 6 | not listed | | |
| Builder sources (`adapter`, separate verify) | 9 | not listed | | |

- Not listed on macOS: `canonical_job_paths_match_only_their_own_mounts` (`settings/computer.rs`), three cases and
  the ignored `child` in `runs/windows.rs`, and `commit_waits_for_a_reader_of_a_staged_input` (`runs/transfer`).
- Ignored helpers: `runs::worker::size::tests::child`, `operations::delivery::tests::stalled_sender`, and the
  Windows-only `child` in `runs/windows.rs`. Parent tests start them.

| Python script | Methods | Owner | Host condition |
|---|---:|---|---|
| `tools/builder/test_plan.py` | 17 | `workflow` | none |
| `tools/test_check_history.py` | 14 | `history` | some need POSIX, macOS or Node |
| `tools/test_package_helper.py` | 5 | `package` | one class needs macOS |
| `tools/test_scenarios.py` | 7 | `scenarios` | none |
| `tools/check_jobs.py` | 6 | host regression | built programs and replay |
| `tools/check_bridge.py` | 6 | host regression | built programs and replay; 2 only check folder guards |

Rules, database queries, lab groups, app inspection and measurements are driver checks, not counted above.

### Pinned Cargo filters (all cases matched, ignored included)

| Filter | Target | Cases | Ignored | `replay_*` |
|---|---|---:|---:|---:|
| `schedule::` / `memory::` / `relay::` / `runs::` | lib | 23 / 5 / 9 / 47 | 0 / 0 / 0 / 1 | 1 / 0 / 0 / 8 |
| `bridge::` / `engine::` / `execution::` / `files::` | bin | 14 / 18 / 25 / 17 | 0 | 1 / 1 / 4 / 0 |
| `gateway::` / `operations::` / `queue::` / `settings::` | bin | 3 / 31 / 13 / 15 | 0 / 1 / 0 / 0 | 3 / 0 / 0 / 0 |
| `submission::` / `shared::` (`engine-shared`) | bin | 8 / 14 | 0 | 4 / 1 |
| `page-queue` / `page-files` / `page-settings` | pages lib | 57 / 10 / 6 | 0 | 0 |

The engine filters cover every listed lib and bin case exactly once. No filter matches another module by substring.

### The 24 included leaf files

`include!` adds no module, so a leaf's cases carry the parent's module name. A filter from the file name finds nothing.
All cases in each leaf were found in the list. The Queen leaves are in `backend/pages/src/queue`, not the engine.

| Leaf folder (module prefix, target) | Leaf: cases | Pinned checks per leaf |
|---|---|---|
| `engine/src/schedule/tests` (`schedule::tests::`, lib) | dispatch 9, capacity 6, cutoff 7, seeded_queues 1 | `schedule` (T1) |
| `engine/src/operations/tests` (`operations::tests::`, bin) | selection 4, moves 5, removal 4, notifications 8, replacements 2, logs 2 | `operations`, `whole-way` |
| `engine/src/files/work_tests` (`files::work_tests::`, bin) | cleaning 4, collection 5, undo 4, links 2 | `files`, `whole-way` |
| `pages/src/queue/schedule/tests` (`queue::schedule::tests::`, lib) | machines 4, zoom 2, tracks 6, idle_time 9 | `page-queue`, `window` |
| `pages/src/queue/tests` (`queue::tests::`, lib) | editing 11, reordering 5, history 3, pagination 4, timeline 5, desktop 2 | `page-queue`, `window` |

## The 23 `replay_*` engine cases

Guarded means: without a replay home the body returns `Ok` early and counts as passed.

| Module | Target | Guarded (18) | Ordinary (5) |
|---|---|---|---|
| `runs::worker::tests` | lib | `replay_usage_and_live_controls`, `replay_failures_are_not_successful_exit_codes`, `replay_with_keep_changed_during_a_solve`, `replay_reattach_by_journal_and_stop`, `replay_completed_during_restart_does_not_launch_twice` | |
| `runs::worker::remote::tests` | lib | `replay_reconnect_after_start_and_repeat_receipt`, `replay_helper_restart_finds_the_same_process_and_stops_it` | |
| `runs::command::tests` | lib | | `replay_must_be_explicit_and_isolated` |
| `schedule::tests` | lib | | `replay_needs_an_explicit_link_and_production_needs_comsol` |
| `submission::tests` | bin | `replay_submission`, `replay_again_keeps_the_original_project_and_rejects_a_stale_history_number`, `replay_model`, `replay_size_only` | |
| `gateway::tests` | bin | `replay_queued_inputs_survive_edits_before_preparation_or_transfer`, `replay_submit_from_helper_and_restore_only_matching_sources`, `replay_fetch_protects_results_until_receiver_acknowledges` | |
| `execution::tests::remote_tests` | bin | `replay_preview_uses_verified_helper_limits`, `replay_disconnected_recovery_and_lost_receipt_never_repeat_a_start` | `replay_cursor_and_measurement_commit_together_and_only_once` |
| `execution::tests` | bin | | `replay_and_production_never_share_checked_work` |
| `engine::sizing::tests` | bin | `replay_measures_only_the_two_ends_and_reuses_them` | |
| `shared::doors` | bin | `replay_file_command_stays_active_through_capture_and_refusal` | |
| `bridge::tests` | bin | | `replay_mapping_requires_a_separate_approved_helper_home` |

## V03: modes and scope (pinned selector)

- In a throwaway repository, `changed()` returned staged, unstaged, deleted, both ends of a move and new paths
  as one union.
- `--mode` quick, standard and direct gave the same tier, checks and gaps for one test leaf.
- A manual plus an unknown path stayed blocked with no mode, quick and direct.
- A review path gives T0 with no checks. `test_plan.py` also covers blocked runs in quick mode and release
  with direct mode.

## Open

- Windows names, the Windows app tests and the Builder source tests still need a listing on their host or route.
