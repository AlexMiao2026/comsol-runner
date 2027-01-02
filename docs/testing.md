# Testing the runner

Run from the repository root after [setup](../README.md#build-and-run). Times are rough budgets with
dependencies installed. Use a new empty local folder as `COMSOLQ_HOME` for each manual engine test.
Keep that setting for every client and for `comsolq engine stop`. Never use the normal queue.

The [test directory helper](../tools/scratch.py) creates private queues under
`/Volumes/APFS/0_tmp/testing/comsol-runner/` on a Mac, falling back to
`~/Code/0_tmp/testing/comsol-runner/`. On Windows it uses
`D:\Code\0_tmp\testing\comsol-runner\`, then `%LOCALAPPDATA%\0_tmp\testing\comsol-runner\`.
Each computer chooses its own folder. The scheduled restart probe requires the Windows
temporary folder. Build targets and saved scenario reports keep their existing locations.

## Daily selection

Set `RUN_HISTORY_SOURCE` before actual tests and builds. Use `cli` for a manual run, `ci` for CI
or the agent's own name (`codex` or `claude`). Missing or unknown callers stop before execution.
Plans, lists and help stay local and write no history.

The project selects checks first. Its `workflow` unit tests prefer Quick and run locally.
Other selections, mixed inputs, unknown files and host regression prefer Standard and enter
Builder's queue once. The worker checks the current inputs again. In CI or an independent
checkout without Builder, the project records Direct when no queue is available. Builder's
own `workflow comsolrunner run` enters the queue by default. Explicit `--mode quick` and
`--mode direct` run outside it. A worker already assigned by Builder always records Standard.

Preview the selector tests from this repository, then run the same arguments.

```text
python3 -B tools/builder/test.py plan --check workflow --json
python3 -B tools/builder/test.py run --check workflow --json
```

Append `--mode standard` to both commands to use the queue, or `--mode direct --reason debug`
for local investigation. Reasons are optional. The categories are `debug`, `toolchain`, `offline`
and `other`. Overrides preserve the selected checks and all approval requirements.

```text
Git changes or --paths -> tools/builder/test.py -> plan.py -> tools/testing/modules/*/suite.json
--module or --check    -> tools/builder/test.py -> plan.py -> focused checks
tools/check.py         -> tools/builder/test.py -> host.py for --rules or --full
tools/check_scenarios.py -> tools/builder/lab.py -> tools/scenarios/
Builder build            -> tools/builder/src    -> native artifacts
```

[Project checks](../tools/builder/host.py) and [scenario runs](../tools/builder/lab.py)
share [step reporting](../tools/builder/checks.py). A full scenario run calls the project
entry point with `run --full` before building the lab.

From the root use `python3 -B tools/builder/test.py plan --paths backend/engine/src/schedule/resources.rs --json`.
Replace `plan` with `run` to execute the reviewed selection. Use `list` to discover modules and checks.
For example, `plan --module files` includes both `files` and the engine integration check `whole-way`.
Use `plan --check files operations` for those two unit filters alone. Use `--paths` for Swift source inputs.
Choose only one selector. Regression still requires `--full` or `--node release`.
Checks of one package and target share one Cargo process. Each of their filters still needs a
passed case of its own, and an ignored case never counts.
Bare `run`, Builder `test` and `tools/check.py` select staged, unstaged and non-ignored new files.
Both sides of a move count. A clean tree and prose need review only. Batch related edits.
An unmapped path requires review before running. Stop when [the evidence](#reusing-evidence)
covers the task.
The commands emit one JSON document. Child stdout and stderr are tagged on stderr, including
warnings on success. When present, `diagnosticRef` names the full private text log under the
execution host's Builder General `run-history/comsolrunner-diagnostics/` directory, or under
`comsolrunner-diagnostics/` in `RUN_HISTORY_DIR`. Redact tool output before sharing. The summary
retains the first failing process code and individual step results. A cancellation stops subsequent
checks. A negative exit code denotes a signal and the shell returns 128 plus its number.
Check `status` and `gaps` as well as the exit code. The `adapter` and `replay` checks are
deferred. A run that selects one ends `partial` with exit code 1 until that work is verified
separately. A review needs no execution and an incomplete selection is blocked.

Use these examples with `python3 -B tools/builder/test.py plan --paths` from the root.
The first six paths are relative to `backend/engine/src/`.

| Input | Selection and limits |
|---|---|
| `files/clean.rs` or `files/clean/recovery.rs` | T3 for the cleanup code and all its children. A daily run stays incomplete, including a mixed edit with an undo test. |
| `files/work_tests/undo.rs` | `files` alone, including the interrupted move parents. Never start their ignored child directly. |
| `runs/windows.rs` or `runs/windows/resources.rs` | `runs` on Windows with exact job and restart cases. Other hosts defer `runs-windows`. |
| `runs/unix.rs`, `runs/unix/mac.rs`, `runs/unix/linux.rs` | The shared file needs macOS or Linux. Each child needs its own OS. A mixed common worker edit still runs local cases. |
| `schedule/mod.rs` | T2 with `schedule` and the `engine` binary filter. A scheduler test leaf alone keeps the library filter. |
| `schedule/forecast.rs` | T2 with `schedule` and `queue`. With both public files changed, the binary filters share one process. |
| `tools/test_check_history.py` or `tools/test_scenarios.py` | Only the edited test script. Adding the workflow runner or a scenario implementation restores its consumers. |
| `tools/scenarios/node.py` or `tools/scenarios/remote.py` | `history`, `scenarios` and the two `bridge-folders` checks. The combined Bridge script also keeps deferred replay. |

Use `plan --module lab` to see the same history, scenario and separate `test-lab` build
requirements as a lab source edit. A gap grants no permission to build or run a workload.
The worker evaluates platform requirements again. A name in `deferred` keeps the result
partial even after local regression. Check the same input on the named host.

Ordinary schedule and memory edits filter engine unit tests. Changes to shared messages include the
engine, pages and CLI. Use the explicit Builder adapter verification for recipe changes. Missing
checks remain incomplete. Database schema or production cleanup changes require explicit host regression with
`--node release` or `--full`. Builder `test full` also checks that build inputs are idle. Qualify
releases on both hosts. Keep scenario runs separate.
Use explicit Mac host regression for `Package.swift`, the native bridge and app build inputs.
For binding generator changes, also compare both Swift files, both headers and the module map
before and after the edit. Verify a clean build and an incremental change through the published
application. See the [binding checks](../dev_note/2026-12-31-build-performance/README.md).
The manifest sets target dependencies and needs a full Swift build to verify them.
Host regression builds the replay executable and sets the required environment for replay and
live page tests.
The `manual` field lists individual Windows restart, research, real Python job and measurement inputs
with the reason each needs separate verification. New, unmapped paths appear in `unknown`.
Either field blocks the entire path selection, including a mixed or release selection.
Preview and run a separate focused scope for the checks you can verify independently.
Only run installation, real solves, remote jobs and measurements with separate authorization.

### Python jobs

Preview both offline suites with `plan --check python-sdk python-example`. Each runs in its
own Python process and should take seconds. Each must pass at least one test with no failures.
Host regression includes both. Neither starts a queue.

| Changed path | Check |
|---|---|
| `sdk/python/` | `python-sdk` checks command arguments and replies with a simulated client process. |
| `examples/async_optimization/` | `python-example` checks the example with local test data. |
| `tools/python_jobs/` | Manual. Use isolated queues and approved computers to check real jobs and transfers. |
| `tools/python_bench/` | Manual. Measure on idle computers in a separate session with no other tests or builds. |

### What a page edit needs

The library tests are those inside `backend/pages/src`. The window test is
`backend/pages/tests/window.rs`, which drives the pages through their public actions.

| Edit | Proof |
|---|---|
| Logic of one page | Library and window tests. All five pages select `page-frame`, the library tests in `src/window.rs`. Queen, Files and Settings add their own filter. |
| A Queen test file in `queue/tests/` or `queue/schedule/tests/` | `page-queue` alone. |
| `window.rs` or what the pages share | All library tests, the window test and the CLI. |
| What an action does in the engine, its files or watched updates | Also replay. The [live page test](../backend/pages/tests/live.rs) runs only in host regression. The planner does not ask for it, so decide this yourself. |
| A field of a view or an action | Also native: the Windows contract test on Windows and the Mac bridge build on a Mac. |
| Generated `frontend/windows/src/shared/contract.ts`, including deletion | `pages-apart` and the Windows `contract` comparison before `typescript`. A missing or stale file fails. Other hosts defer the comparison and block the consumer. |
| Styles | Ordinary CSS selects `pages-apart`. Both `files/files.css` lists add `colours`. The design palette, generated tokens and generator keep `colours`. |
| Other TypeScript or Swift | `pages-apart` and `typescript` or `swift`. `swift` checks syntax only. A deleted file, or a changed target, bridge or public type, needs a Mac build. Check the look with [visual checks](#visual-checks). |

The Windows contract test compares `frontend/windows/src/shared/contract.ts` with the types of
the pages and writes nothing. To renew the file on purpose, run this in PowerShell, then review
the diff and run `npm run check` in `frontend/windows`.

```powershell
$env:COMSOLQ_REFRESH_CONTRACT = 1
cargo test -p comsol-runner-windows --test contract
Remove-Item Env:COMSOLQ_REFRESH_CONTRACT
```

Host regression on Windows runs this test before the page build, which checks TypeScript once.
Both verification routes remove the refresh flag from the child environment.

### Replay cases

Engine tests named `replay_*` that need the replay program are ignored in ordinary Cargo runs.
Asked for without a valid replay home, they fail. The other `replay_*` tests run as usual. Only
host regression runs the ignored ones, using the prefixes in
[`REPLAY_CASES`](../tools/builder/host.py), a private home and the replay program it just built.

- Gateway has only replay cases. `plan --paths backend/engine/src/gateway.rs` selects `whole-way`
  and the deferred check `replay`, so the run stays `partial`. Edits to the job or helper client
  scripts and to `TipSweep.java` select `replay` too.
- Runs, submission, execution, engine sizing and shared door edits run their other cases. `gaps`
  names the replay cases left out. Such a run can pass, but it does not cover them. An edit to a
  file in `REPLAY_FILES` also selects `replay`, so it stays `partial`.
- Host regression lists ignored engine cases once. Unknown prefixes, missing groups and duplicate
  names fail discovery. Each listed replay case must pass exactly once in the same private home.
  A passing sibling cannot cover a missing, ignored or failed case.

### Queue reliability

Use stand-ins and keep the same private home across restarts within each case.

- In replay, `replay_refused_stop_keeps_the_same_worker_and_booking` checks a failed stop with
  the link still open. Expect one attempt, its booking until confirmation and one end. Run the
  Windows worker tests separately on Windows for empty, partial and mismatched process identities.
  Check that recovery neither launches a second worker nor stops an unrelated process.
- The [undo tests](../backend/engine/src/files/work_tests/undo.rs) interrupt clean and undo after
  linking, during moves and after commit. Restart twice and check both names, contents and the undo
  deadline. On a conflict, preserve both files and `file-move.json`. Check ownership and contents
  before resolving the conflict, then retry recovery. Never clear the trash to force recovery.
- In page editing and operations tests, change four cores to eight while an old control requests
  two. Expect eight to survive, even in a group. Review the new value and retry from a fresh view.
  Check intervening starts, replacements and a clock update.
- Capacity tests reverse the computer order and compare wait reasons and watched changes.
  Dispatch tests free four cores at 10 seconds and four more at 100. The smaller job runs from
  10 to 160, then the eight-core job finishes at 180. Check the original queue stays unchanged.

### Experiment number upgrade

Keep these checks offline with a private queue and simulated computers. The [schema
history](../backend/engine/database/README.md) describes the migration.

1. Start with a version 8 fixture containing a batch and an ended run. Check the saved
   pre-upgrade copy, foreign keys, J numbers, input and result paths, then open it again.
   Old rows must still work without an experiment. A failed upgrade must leave the old data intact.
2. Submit the same keyed sweep to two targets, then reverse the rows. Check that a pair shares
   the base ID, each target gets one job and a repeated request finds it. Try a conflicting
   input and a preview. Neither may consume a number. Check concurrent submissions and restarts.
3. Check Auto before and after dispatch. Stop before launch, retry after a failed solve and
   change a machine code. Check earlier attempts retain the actual code. Confirm that
   [show, list and fetch](agents/cli-api.md#experiment-numbers) agree with the two windows.
   Verify the fetched metadata against the matching member of the batch.

For deployment, confirm that both computers have finished their jobs and transfers and that
the project has stopped submitting. A disconnected worker is not evidence of completion.
Save the queue and job folders separately. Upgrade all components together using the
[installation and recovery guide](agents/commands.md#engine). Check engine logs, existing
job IDs and folder paths before enabling new submissions. Never point an older engine at
the upgraded database. On failure keep both copies and reconcile completed work before restoring.

### Host regression replaces a focused selection

A path that needs T3 replaces the focused checks with `regression`. The plan lists the replaced
checks in `retained` and keeps the reasons and gaps of each path. `adapter` and unmet host requirements stay deferred. `--full`
takes no path list, so it records that it certifies no particular change. To keep what each path
asks for, run

```text
python3 -B tools/builder/test.py plan --paths Cargo.toml tools/builder/src/main.rs --node release --json
```

This example retains `adapter` and `workflow` and still needs
`Builder verify comsolrunner`. Proof from one host says nothing about the other.

### What Builder reads

`plan` adds a `selection` object after the native fields, in the format of Builder's
`docs/schemas/v3/selection.schema.json`. Nothing else in the output changes. A queued run writes the
same object when Builder sets both `BUILDER_QUEUE_WORKER=1` and `BUILDER_TEST_SELECTION`. It writes it
after `dispatch` takes the receipt and before any check starts. If it cannot, it exits with code 2,
runs nothing and leaves no receipt. The receipt then has one outcome per step. Without these
variables, the run and its receipt are as before.

```text
plan.py: checks, deferred, gaps -> test.py schedule: units in run order -> selection.py
  steps:   one per Cargo process, other check, host regression or --rules, with its exact command scope
  pending: deferred checks, a consumer of a deferred check, each open gap, manual, unmapped and review paths
run: history steps of each unit -> one outcome: passed, failed, blocked, partial or skipped
```

A step from changed paths names its `consumers`, each a `module` and a `kind`, read from the suite
declarations. `owner` is the suite that owns a changed path. `imports` is another module whose own
check runs because that suite lists it and whose paths do not include the file, such as `engine` for
`schedule/mod.rs`. `platform` is a host check such as `runs-windows`, and `contract` the generated
Windows contract check. A step for `--module`, `--check` or `--rules` names none. A step that would
name more than 512 names none.

A Cargo step has the target before `--`, then its filters and each required case as `--require`.
A whole target has no filter before those cases. Inspection steps (`pages-apart`, `colours`,
`links`, `example`) only read files. They never stand for a process, a Windows launch or file
recovery. A unit that raised or was interrupted failed. One that left no history step did not run,
even if nothing counted a problem. A cancelled run reports no outcomes.

Each gap is a pending item with the native text as its reason. Each manual path has its own. A gap
that a selected step verifies is a reason of that step instead. Host regression closes the deferred
suite gaps and the app gap of its own host: `gap:windows-frontend` on Windows, `gap:mac-app` on a
Mac. The other host's app gap stays pending. Replay of a focused check, such as `replay:engine` for `schedule/mod.rs`, stays pending until host regression
passes, so such a run ends `partial` in Builder. So do prose, a deferred check and every
host-regression release, which still needs the other platform. A refused run, such as a daily
`files/clean/recovery.rs` at T3, has no steps. Its units are pending with the reason, beside
`gap:release` and `gap:other-platform`. The note that `--full` certifies no particular change is a
reason of its step, not pending work. The source kind is `paths`, `worktree` for bare `run`, or
`module` for `--module`, `--check`, `--rules` and release without paths.

### Reusing evidence

Reuse a pass only while the sources, shared fixtures, dependencies, generated files, selected cases,
host, features, profile and environment all stay the same. A commit, push or handoff without such a
change needs no new run. After a later edit, repeat only the part it affects. A failed, partial,
deferred, skipped or blocked step is never proof.

### Maintaining the selection

Each [module](../tools/testing/modules/) declares repository paths, check IDs and the tier in
`suite.json`. Optional `gaps` name work that those checks cannot prove, each with a `kind` and a
`text`. A `deferred` gap is closed by host regression. A `manual` gap needs a
person's decision or approval.
Optional `execution.preferredMode` is `quick` or `standard` (the default).
Use Quick for independent, normally subsecond checks. An optional nonnegative integer
`execution.expectedDurationMs` is an estimate and never stops a check. A single star matches within one path component and two stars match across directories.
The highest priority wins when paths overlap. Equal top priorities require review. The
[planner](../tools/builder/plan.py) owns Cargo filters and combines consumers. Use the
[runner](../tools/builder/test.py) to add commands. A declaration cannot supply a command.
The queue, schedule, operations and file test modules include separate Rust files by behavior
so that exact Cargo filters keep working. Their parent test files own shared fixtures. An edit to
one of these files alone selects its unit filter without the integration test.

The Rust adapter owns [build tiers](../tools/builder/src/project.rs) and
[installer dispatch](../tools/builder/src/main.rs). After changing targets, run
`python3 -B tools/builder/targets.py` to update the generated
[target inventory](../tools/builder/config/targets.json). The `workflow` check detects drift.
Windows resource mapping stays in [the package configuration](../tools/builder/package/windows.json).

## Recording standalone commands

Use Builder for registered builds. Set `RUN_HISTORY_SOURCE` to `codex` or `claude` for agent work.
The project scripts record direct checks, replay, local solves, restart probes, measurements,
Mac builds, helper packaging and Windows npm commands. An enclosing workflow records its own
steps once. Keep `RUN_HISTORY_PARENT_ID` for the recorder to set. Plans, discovery and help
create no record. Use the full flag names to request execution.

The raw Cargo examples below show the underlying commands. For an individual command outside
a project workflow, wrap it once from the root. This example assumes a fresh `COMSOLQ_HOME`.

```text
python3 -B tools/run_history.py --root . --project comsolrunner --module schedule -- cargo test -p comsolq-engine --lib -- schedule::
```

On Windows use `py -3 -B` in place of `python3 -B`. For an independent build add `--kind build`
before the first `--`. Never wrap the project scripts again. Stop if recording cannot start.
Report a failed final write separately and keep the original result.

## Test commands by tier

To preview all 48 jobs without building, starting an engine or connecting to another computer, run

```text
py -3 tools/check_scenarios.py
```

On a Mac replace `py -3` with `python3`. Each row is a separate choice. T1–T6 are names for
requesting a specific run. Copy the command in the table or follow the linked steps.
The scripts have no `--tier` option.

The check scripts save a summary under `tools/testing/running-history/YYYY-MM/<runId>.json`
and in the host's Builder General run history. The scenario preview creates no record.
`--build-only` writes to `tools/builder/running-history` instead. Scenario summaries show
the mode, groups, phase times and outcomes. With `--full`, the project check has its own
record linked to the scenario run. The detailed job evidence stays in the private report.
If Node is unavailable, the project check marks the example comparison as skipped and
records partial coverage when the other checks pass. To test history in isolation, run
`py -3 -B tools/test_check_history.py`. Its disposable project and host mirror use no real jobs.

| Tier | Choose it for | Command from the repository root | Expected scope and time |
|---|---|---|---|
| T1 · Unit | One module, e.g. scheduling or memory | `cargo test -p comsolq-engine --lib -- schedule:: memory::` | Check that the intended tests ran. Seconds with a warm build. [Other modules](#jobs-without-comsol) |
| T2 · Integration | Engine state, commands or storage | `cargo test -p comsolq-engine --test whole_way` | Temporary engine, watches and restart. Seconds to minutes. For jobs or transfers also use [client tests](#helper-and-page-checks). |
| T3 · Regression | Release or high risk | `py -3 tools/check.py --full` | Project checks on this platform. Budget 1–2 minutes with dependencies installed. No SSH or real solve. |
| T4 · Local replay | Scheduling, recovery, Cutoff or memory protection | `py -3 tools/check_scenarios.py --run` | Local queue and helper, 48 jobs and separate pressure checks. Budget 15–30 minutes after a warm build. [Pick one group](scenarios.md#run-one-group) |
| T5 · Two computers | A physical connection or solver comparison | [Prepare the helper and choose SSH replay or real solves](scenarios.md#physical-computers) | 48 replay jobs over SSH or 38 real jobs. Allow several hours for COMSOL. Ask before any remote solve. |
| T6 · Overnight | Long runs, recovery and resource use | `py -3 tools/check_scenarios.py --run --full` | T3, T4, extra cases, eight hours of replay waves and a Windows idle measurement on Windows. Local by default. [Options](scenarios.md#overnight-runs) |

**Reading the result.** For T4–T6, use the report directory printed by the driver. Check
`status.json` for `passed`, completed phases and exclusions. Open `workload/results.json` for job IDs
and attempts. A complete 48-job replay expects 42 successes, 4 planned failures and 2 stops across
54 attempts. See [failure evidence](scenarios.md#evidence-and-limits) for individual cases.

Tiers and levels are different scales. A tier names a run to ask for. The levels below describe
how wide a check is, and the numbers do not match. **T4 is local replay** with stand-in solver
output. Level 4 is [real runs](#windows-queue-with-local-comsol) that start COMSOL. Use “T5 SSH replay”
or “T5 real solves” to specify the two-computer mode. The planner's `tier` field only goes from
T0, review only, to T3.

## Which checks to run

| Level | When | Run and check | Time and resources |
|---|---|---|---|
| 1. Function | While working on one module | Run the affected tests, e.g. `cargo test -p comsolq-engine queue` and `cargo test -p comsolq queue`. Check the intended cases ran and passed. | Seconds with a warm build, local CPU |
| 2. Integration | A shared type, storage or command changes | `cargo test -p comsolq-engine --test whole_way` and the affected client tests. Check the same change through the engine and its clients. | Seconds to minutes, temporary database and local processes |
| 3. Build and regression | Major changes and release | Windows `py -3 tools/check.py --full`, Mac `python3 tools/check.py --full`. Require a clean exit. Check affected native consumers on each required host. Inspect windows separately. | About 1–2 minutes per system, compiler, disk and local database. Allow longer for a cold build. |
| 4. Real runs | At the relevant [roadmap](../plan/roadmap.md) step | Follow that step's cases and compare results, files and remaining processes. Ask before running COMSOL on another computer. | Minutes to hours, COMSOL, memory and sometimes GPU |

Level 3 includes rules, formatting, lint, tests, the [replay cases](#replay-cases), builds, command
checks with replay and a database exercise. It runs no real solves. Add `--rules` for just the folder,
dependency, colour and link checks and, when Node is available, the example comparison.
Record skipped checks. For a release or major change repeat all applicable levels and the checks below.

## Jobs without COMSOL

For level 1 run the line for the code that changed. Check that the filter selected the expected tests.

```text
cargo test -p comsolq-engine --lib -- schedule:: memory::
cargo test -p comsolq-engine --lib runs::
cargo test -p comsolq-engine --bin comsolq-engine -- submission:: operations:: files::
cargo test -p comsolq-engine --bin comsolq-engine -- execution:: engine:: settings::
```

Gateway has only [replay cases](#replay-cases), so it has no line. These runs report other replay
cases as ignored.

The scheduler checks limits, order and previews on 10,000 seeded queues. Windows worker tests use
local child processes to check memory limits, usage and suspension. The `whole_way` test above
checks watches, a second engine, and settings and undo across a restart.

After job changes run the level 2 [replay check](../tools/check_jobs.py). Allow about 35 seconds
after the build. On the Mac replace `py -3` with `python3`.

```text
cargo build
cargo build -p comsolq-engine --example replay
py -3 tools/check_jobs.py
```

Each case copies the programs into a fresh temporary folder with the
[shared client setup](../tools/check_clients.py). The CLI, engine, database and file operations are
real. Replay supplies synthetic compiler and solver output.

- A saved watch cursor resumes after an app and queue restart and replays both pause changes.
- `progress` and `watch` report live job changes for one batch and for several projects.
- Numbered sweeps and concurrent submissions check that stable keys find the same experiment
  and that competing requests cannot allocate the same number to different inputs.
- A two-run batch checks previews, duplicates, project boundaries, messages, fetched file hashes,
  cleaning, undo and submitting a saved model.
- Exit zero without `ALL DONE` must fail. A partial model must survive cleaning followed by a
  restart and undo.
- A Cutoff stops a running job, which starts again afterwards and finishes.
- A running job must finish in one attempt across a restart. A separate stopped job must keep
  its note.

These cases cannot verify COMSOL compilation, solver behaviour or numerical results.

### Guide-only replay on Windows

To repeat R12, copy the three programs and set up a fresh project as in
[`check_jobs.py`](../tools/check_jobs.py). Before running any command, set `COMSOLQ_HOME` to a
new empty folder and `COMSOLQ_REPLAY` to the absolute path of the copied `replay.exe`. Use the
copied CLI in that environment throughout, including when stopping the test engine.

Add `//REPLAY fail` as the first line of the project copy of `TipSweep.java`. Give the agent only
[the guide](agents/README.md) for runner instructions. Ask it to submit the script, wait, inspect
the failure, remove the test line and try lengths of 40, 50 and 60 mm in one batch. On Windows
the first wait returned 1 and the log said `Entity has no selection`. After the correction,
wait and fetch returned 0. Check for three done rows, three numeric tables and three replay PNGs.

## Helper and page checks

Level 3 includes the following checks. Use the same debug programs and replay build as above.
Allow tens of seconds per integration check with local processes and temporary folders.

- **Helper jobs and transfers.** Run `py -3 tools/check_bridge.py` after changes to routing,
  recovery or files. The [test](../tools/check_bridge.py) connects a queue and a helper in
  separate temporary homes through a local bridge. Only the queue may create a database.
  Process checks cover a reconnecting watch, concurrent submissions, the helper's stop
  and reconnect, and jobs with transfers both ways. A paired experiment must keep its base
  number on both computers and deliver the right metadata on fetch. Folder checks
  need no build. Preview `python3 -B tools/builder/test.py plan --check bridge-folders` and use
  `run` with the same selector. Full regression runs the combined script once.
  With solving paused, 33 CLI clients submit at once from both ends. All must succeed on
  the first try. Both `list` and the Queen view from `timeline --slots --json` must show the
  same 33 distinct waiting jobs on both clients, with no solve attempts.
  The engine tests also hold both workers busy, fill all 128 waiting slots, check that excess
  work is refused while pause still responds, then release the workers and retry.
  Replay changes or removes a script, its inputs, a CSV and a model after capture. Local checks
  and helper transfers must use the captured bytes and keep the original source paths.
  A pending helper wait must survive a queue restart with the same solver attempt. Check
  submission in both directions, separate `--mine` results, stop with a partial model and
  cleanup after acknowledgement. A destination conflict must leave the existing file intact
  and the results unfetched. A successful fetch must match the source hashes.
- **Helper setup.** Run `py -3 -B tools/test_package_helper.py` after packaging changes.
  The [package tests](../tools/test_package_helper.py) use temporary files and mock system
  commands. Check rejection of damaged packages, links, mismatched builds and existing
  queue or jobs folders. See the [owner's setup instructions](agents/commands.md#machine).
- **Page actions.** When a change affects what an action does, run the full level 3 check.
  See [what a page edit needs](#what-a-page-edit-needs).
  It sets `COMSOLQ_TEST_BIN_DIR` and `COMSOLQ_REPLAY` for the otherwise ignored
  [live test](../backend/pages/tests/live.rs). The CLI and Rust window share a temporary
  engine. For R16 the test pauses the queue and submits one batch of 300 runs. Changing its
  priority from Medium to High through the CLI must reach the watched Queen page within
  three seconds. Also check bulk priority, drag preview
  and drop, a limit and its undo after a later command, a running job across window close
  and reopen, and a clean preview followed by deletion and byte-for-byte restoration.

Record native [visual checks](#visual-checks) separately. These tests do not open a desktop
window, use real SSH, install a login service, wake an external client or run COMSOL on a Mac.
Real cross-computer solves and daily use still need separate verification.

## Whole batches

In a test database prepare one submission of 100 runs. Fail the first, then finish the other 99
successfully. Include an unrelated successful submission. Check the real CLI against this engine.

    comsolq list --state failed
    comsolq list --state failed --json

The text must identify the failed batch. JSON must contain that batch and all 100 latest runs once
each, including the earliest failure. Check an active batch too, with older completed runs outside
the last 60 ends. A superseded run must never appear. Allow minutes and a temporary database.

## Windows queue with local COMSOL

After solver changes run `cargo build`, then `py -3 tools/check_local.py`. After changes to
process handling or recovery use `py -3 tools/check_local.py --restart` instead. Allow several
minutes, two cores and a local COMSOL 6.4 installation in the standard location. Start with
COMSOL idle and closed. The [script](../tools/check_local.py) runs one solve at a time, checks
for leftover COMSOL processes and keeps the temporary folder on failure.

The regular check runs [TipSweep](agents/TipSweep.java) on the CPU, solves its saved model
through RunModel, then tries cuDSS if the engine reports a free, allowed GPU. Record a GPU skip
separately. Check for one completion marker per run, a fetched PNG and matching CSV values at
eight frequencies from 50 to 400 Hz. The relative tolerance is `1e-6`. In a Windows run the saved
model matched the CPU table exactly. The largest GPU relative difference was `1.47e-9`.
The comparison covers the exported table. The script checks only the image signature.

`--restart` first runs a finer CPU sweep in a separate temporary queue. The engine stops during
the sweep. A new engine must find the same live solver by process ID, creation time and Windows
job. Require one attempt, all eight steps, exit zero and positive memory, reserved memory and
cap readings on both sides of the restart. In the Windows check the engine stopped at 100 Hz,
the sweep reached 400 Hz and the usage log held 12 samples. Both test queues closed cleanly.
This checks a controlled engine exit during a solve. It leaves forced crashes, login and reboot
untested.

## Windows model size

After changes to measurement, use a separate empty `COMSOLQ_HOME` with replay unset. Copy
[TipSweep](agents/TipSweep.java) to a temporary project with an empty `AGENTS.md`. From that
project use the debug CLI for each command. Allow two cores and a 4 GB cap for up to ten minutes
of measurement, plus compilation.

```text
comsolq engine start
comsolq measure TipSweep.java --dry-run --json
comsolq measure TipSweep.java --json
comsolq engine stop
```

Expect `data.measurement` to change from `preview` to `mesh`. Check the size, memory estimate
and `solverWorkSeen`, then verify no test solver remains. One Windows measurement reported
3,813 degrees of freedom and 582 elements in about 17 seconds, with a 3 GB estimate.
The worker stops at the first size reading it receives. COMSOL can buffer that line. In this
case the log already showed an iteration and the next frequency, so `solverWorkSeen` was true.
A false value only means the log showed no solver work by then.

## Windows engine restart

Run this optional level 4 check after changes to Windows process handling. Allow several minutes,
two CPU cores and one local COMSOL 6.4 run. From PowerShell on the computer doing the solve, run

```powershell
cargo build -p comsolq-engine --features restart-probe
.\tools\check_restart.ps1
```

The [script](../tools/check_restart.ps1) compiles TipSweep in a new temporary folder and starts
the same temporary Task Scheduler task twice. It has no triggers and runs as the signed-in user.
The probe bypasses the normal queue. The first engine exits during the sweep. The second must find
the same live process by ID, creation time and Windows job, see a later frequency and report exit
code zero. Expect one `[config]`, one `ALL DONE` and nonempty `tip.csv` and `field.png`.

The script unregisters the task and removes the folder on success. On failure it tries to unregister
the task and reports the folder. Check for surviving processes before cleaning up that folder.
This tests a controlled exit only. Forced crashes, login and reboot are outside this check.

## Visual checks

For a page change update its [HTML layout](../ARCHITECTURE.md#one-folder-for-each-page) first.
Open it directly, then check navigation in [the preview](../design/app.html). In the
[layout audit](../design/index.html), select the minimum and desktop sizes, or enter a custom width
and height. Switch to the light review palette and back. Check that selections survive and choose
**Check layout** to inspect overflow, clipping and text below 11 px. Review intentional ellipses
individually. Compare the default dark preview with native windows for product changes. Use the
[example commands](../README.md#build-and-run) to open both real windows. Compare all five pages at
normal and minimum widths (400 on Windows, 960 on Mac). Check wrapping below 860 on Windows, readable
labels, reachable controls, matching actions, at least 11 px text and 4.5:1 contrast. Allow several
minutes per desktop. The example is read-only. Use the isolated engine and test files for
changes, removal previews and saved preferences.

| Page | Check in both windows |
|---|---|
| Queen | Zoom at both ends and in the middle while Live follows Now. Drag a run, the ruler and the RAM strip without opening a preview. In history, zoom around the pointer. Drag back to Now or click Live and check the next tick. Check RAM alignment with idle compression. Toggle previews from rows and bars. Compare peak RAM with `comsolq show ID --json`. Check start and end times and reopen a collapsed Finished section from a bar. Check drag and keyboard reordering. Right-click a waiting row to edit resources or priority, then edit a single Next up run and verify its siblings stay unchanged. |
| Jobs | Choose **Open in Jobs** on Queen. Verify the selected run's ID, log and controls. Filter the list by status, search and reverse it. Check that Queen keeps its own filters and preview. |
| Projects | Search, reverse the order and try each status filter. Compare the counts and storage with the selected project. Choose a job filter, then another project: the filter returns to All. Open a job, then use View queue and View files. |
| Files | Select a single file, then a folder. Check copied paths and partial ticks. Open Remove and verify the modal shows the expected paths, total and warnings. Escape must cancel. With isolated test files, confirm and undo, then compare file contents. |
| Settings | Toggle RAM and Next up and check Queen. In an isolated home reopen the window after a custom zoom. Check the saved range and visibility settings. Pause one machine and change the interval on another. Compare their histories, live RAM and pressure with `comsolq recording --json`. |

After Queen changes, allow two more minutes with the [Queen page](../design/queue/queue.html).
No engine or COMSOL installation is needed.

1. Choose different projects, states and search terms in Run timeline and Job queue. Check that each
   panel keeps its own counts and results, including Next up. Collapse each group and open a matching bar.
   Preview a late finished row, switch to Jobs and return. Check the table starts at Running and the preview
   stays open below. Clear both sets of filters. At 24 hours, check the IDs of short runs.
2. In Settings, lower the Windows core limit from 24 to 16 and then to 1. Check that overlapping
   runs keep separate rows, including runs entirely above the limit. Check their slot labels and
   running progress. Next up follows the new limit. Restore 24 and check the same history again.
3. Open the [offline example](../design/app.html#scene=offline). The Mac's progress and elapsed
   times should hold steady. Check the running count excludes these rows. Click the dot by Mac,
   verify the Mac card opens and choose **Reconnect**. Check CPU readings on both computers
   and a GPU reading on Windows only.

## Performance

For changes to queries, updates or rendering, measure before and after on the same quiet computer.
Use the same build profile and sample sizes. Finish all builds and tests first. Run each measurement
alone and record the versions, counts and timings.

For Queen zoom, compare the same timeline at two adjacent zoom levels with 60, 600 and
1,800 runs on 24 rows. Warm up both levels, then alternate them. Include the cost of removing
and restoring runs outside the visible range. Compare times within each platform. Report the
Windows renderer's main-thread work separately from the Mac native layout and drawing time.
Check the same run at both sizes, including an ID that rotates and one too small for text.
Check hover across the progress column and list, right-click, keyboard access, selection, dragging
from a short bar, Live and a change of display scale. Compare screenshots at both zoom levels.

For the ignored `measure_large_queue_forecast` benchmark, set `RUN_HISTORY_SOURCE` as above
and use a fresh empty `COMSOLQ_HOME`. Run this check alone. The [queue comparison](../plan/2026-12-31-queue-reliability/verification.md#forecast-cost)
uses the default test profile. Compare the timed calls inside the test, excluding compilation.

```text
python3 -B tools/run_history.py --root . --project comsolrunner --module schedule -- cargo test --locked -j 2 -p comsolq-engine --lib -- schedule::tests::measure_large_queue_forecast --exact --ignored --nocapture --test-threads=1
```

Check that one test ran. Record the median and maximum of 15 samples for each queue of 10,000
jobs with uniform requests, mixed requests and distinct memory estimates.

- **Database**. Run `py -3 backend/engine/database/check.py` (Mac uses `python3`). Allow about 20 seconds
  and local disk for 12,000 jobs. It fails on accepted wrong data, a bad query plan, a changed job
  order, a failed cleaning undo or damage after interrupted writes. Lines that start with `Timing`
  show speed. R8 allows at most 50 ms per panel query. The script reports the median and longest of
  15 samples per SQL query. It ends with `Functional: passed` and then `Timing: within budget` or
  `Timing: over budget`, which lists repeated queries with any sample over 50 ms. The engine runs
  the startup query once, so that query is outside the limit. An overrun still exits 0, so a passed
  run does not sign off the budget. `tools/check.py --full` prints the full report too. This
  synthetic workload covers selected SQL queries. Check actual panel requests separately before
  signing off R8.
- **Windows engine**. Save both earlier executables together. After `cargo build`, run
  `py -3 tools/measure_engine.py --bin-dir DIR` with that folder, then `py -3 tools/measure_engine.py`
  for the current debug build. Allow tens of seconds per temporary database. Record engine CPU time
  without watchers for five seconds after the first handshake and again for five seconds after a
  second start in the same temporary home. Check whether the daily database copy exists. Older builds
  may have none. Use the second window to compare idle CPU without the cost of making the first copy.
  Compare the median and longest times for 15 warm `files J1 --json` calls. These include command
  startup, communication and JSON parsing. Investigate regressions and
  repeat noisy samples. Check freshness and query counts separately as required by M0.5.
- **Windows and Mac apps**. At M2 record CPU, GPU, memory and disk activity for the engine and window
  separately, visible and hidden. Compare idle periods and a day of use for growth or repeated work.

### Measurements on 2026-12-23

These measurements used a development debug build before the final reconnect fix.
On Windows, with 12,200 jobs, 92,391 files and no watchers, the engine used 437.50 ms of CPU
time in the first 5.01 seconds after the handshake. At the second start with the same queue,
the daily copy was present. The engine used 15.62 ms of CPU time in 5.00 seconds.
Across 15 warm `files J1 --json` calls including CLI startup, the median was 61.23 ms
and the longest took 79.56 ms.

The slowest repeated SQL query was a search with no matches. Its longest sample took
10.79 ms on Windows and 2.14 ms on Mac. The startup query peaked at 35.11 ms on Windows
and 9.21 ms on Mac. Both timings cover SQL only and exclude the rest of the panel request.

## Builder job defaults

[Task classes](../tools/builder/config/workloads.json) cover this project's modules and checks. `workflow` uses one job and `engine` uses two. Keep single-file, sequential and unknown work at one. Parallel tests default to two jobs. Tests never receive the idle cold-build increase. A long runtime alone does not justify more jobs. A grouped run shares one grant.

Agents may lower a request or justify an increase up to four jobs within the machine budget. Only a user may manually exceed those limits. From the Builder checkout, use `./builder workflow comsolrunner run --project-cores comsolrunner=1 --paths <files>` after previewing the same selection. On Windows use `.\builder.cmd`. From the project entry, set `BUILDER_TASK_CORES` for that invocation only in Standard mode. A fixed request above the machine budget waits for an idle Builder queue and runs alone, limited by available logical processors. Keep tighter tool limits. Quick and Direct do not reserve queue capacity. Leave shared settings unchanged.

Update the class declaration with new modules and checks. Check coverage with `./builder project validate comsolrunner --json` from the Builder checkout.
