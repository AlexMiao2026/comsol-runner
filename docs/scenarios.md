# Two-computer acceptance exercise

Use this after changes to scheduling, process control, memory protection or transfers. The
[workload](../tools/scenarios/catalog.py) assigns 48 stable labels to tasks. The runner assigns its
own job and attempt numbers. The [driver](../tools/builder/lab.py) records the mapping.
See [all six test tiers](testing.md#test-commands-by-tier). Start with [T4 local replay](#choose-a-run),
choose [T5 for two computers](#physical-computers) or [T6 for an overnight run](#overnight-runs).

```text
                  +--> queue CLI  --> queue engine + database --> local workers
 driver + report -+                         |
                  +--> helper CLI --> helper <--- test link ----+
                                      |
                                      +--> helper workers
```

The two engines, commands, scheduling decisions, process controls and file transfers are real.
Replay substitutes solver output and selected hardware readings. Only the queue owns a database.
The link can use local pipes or an explicitly selected SSH peer. A loss of that link leaves
the helper and the test supervisor running.

## Choose a run

Start in the repository root with Python 3.10 or newer and the Rust tools in the
[build guide](../README.md#build-and-run). Use `python3` instead of `py -3` on a Mac.
The first command only prints JSON. The second starts T4. Each command with `--run` builds its own
tools and uses fresh temporary homes. Both commands stay on this computer.

```text
py -3 tools/check_scenarios.py
py -3 tools/check_scenarios.py --run
```

| Option | What it exercises | Time and resources to allow |
|---|---|---|
| `--run` | 48 tasks, then separate system pressure cases | About 15–30 minutes after a warm build. One computer, temporary files and several small processes. |
| `--group mix`, `link`, `cutoff`, `memory` or `errors` | Just one group. The memory group includes the separate pressure queue. | Seconds to minutes at the default replay speed. |
| `--pace 1` | Replay at nominal step durations, including a ten-minute outage. Default is 0.05. | Allow several hours. A barrier can shorten a step or hold it open until a condition is met. |
| `--seed 481` | Change the order of independent submissions in the first group. | Same limits and expected outcomes. |
| `--soak-hours 8` | Append waves of seven jobs to one separate queue. Interrupt the link every third wave and restart the queue every sixth. | Eight hours plus the last wave. Record memory and database size after each wave. |
| `--full` | Run the [overnight sequence](#overnight-runs). | Reserve a quiet computer overnight. Use `--soak-hours` to change the duration. |

These times are budgets. Run long checks in the background. Keep other builds and tests away from
performance measurements. A failed step stops the sequence. The full run uses the existing regression
suite for the 300-job page watch, 10,000 seeded queues, helper recovery, database exercise and file undo.
Run platform checks separately on both systems.

### Run one group

Pick one T4 command. To preview that group first, omit `--run`. Add `--keep` to retain the temporary
homes after success. The driver keeps failed runs for inspection.

| Jobs | Focus | Command | Expected job outcomes |
|---|---|---|---|
| 01–20 | Mixed load and priorities | `py -3 tools/check_scenarios.py --run --group mix` | 20 done |
| 21–28 | Disconnects and transfers | `py -3 tools/check_scenarios.py --run --group link` | 8 done |
| 29–38 | Cutoff and GPU contention | `py -3 tools/check_scenarios.py --run --group cutoff` | 10 done in 14 attempts |
| 39–44 | Memory protection | `py -3 tools/check_scenarios.py --run --group memory` | 4 done, 40 and 43 failed as planned, 8 attempts in total |
| 45–48 | Failed outputs and stops | `py -3 tools/check_scenarios.py --run --group errors` | 45 and 46 failed, 47 and 48 stopped |

The memory command also runs the separate pressure checks. The table counts only the numbered
jobs. To repeat a mixed run in a different submission order, add `--seed 481` to the mix command.
Use one `--group` per invocation. It cannot be combined with `--full`.

## Expected work

| Labels | Trigger | Required outcome |
|---|---|---|
| 01–10 | Submit ten inputs as one batch and submit it again | Ten jobs, one final message, no duplicate. Collect tables and images, clean and restore only the selected results. |
| 11–20 | Mix CPU, GPU, saved model, images and tables with paused jobs. Raise a priority, undo, move a row, then release two High jobs. | Both hosts run long jobs. The High jobs use free slots without interrupting work. No warning on the normal cases. |
| 21–26 | Disconnect while 22 and 23 run remotely and 24 locally. Finish 23 offline. Dispatch fixed and automatic jobs. Restart the queue during 24. | Notice the lost link within 15 seconds. Retain 23 until acknowledgement. Start 26 locally while 25 waits. Preserve process identities and the pending wait. |
| 27–28 | Drop the second block of a result, then lose a committed submission reply. | Recover the checked download and match the retried submission to its original ID. |
| 29–38 | Occupy eight cores with four jobs. Submit 38 first as High, then five Cutoffs. | 33 uses the helper. 34 stops 30. 35 stops 29 and 30. 36 stops only GPU holder 31. 37 waits for 36. Check exit before reuse, place, priority and restart order. |
| 39–41 | Report a 9 GB working set with 8 GB budgets and system RAM above Stop. | 40 fails once. The worker records its actual termination call. Check both PIDs disappear, 39 keeps its identity and 41 starts only after release. |
| 42–44 | Give the helper more room, inject a late allocation error twice, then test a Commit warning and a RAM overrun beside another run. | 42 retries on the helper. 43 starts at 4 GB and retries once at 6 GB. 44 keeps running until both RAM conditions hold, then freezes and resumes with its original PID. 44 runs beside 39 before the limits change. |
| 45–48 | Exit zero without a completion marker, write an empty table, request a gentle stop and a forced stop. | Two failures. Only the gentle stop returns a partial model. No stray processes. |

The interruption counts above apply to the fixed eight-core setup. With other limits and workloads,
a Cutoff can interrupt several lower-priority jobs on one computer if needed to fit. It must use
idle capacity first and leave other Cutoffs running.

The standard run has 23 fixed queue targets, 11 fixed helper targets and 14 automatic targets.
It includes 5 Cutoff, 11 High, 21 Medium and 11 Low jobs. Expect 42 successes, 4 planned failures
and 2 requested stops. Four interrupted solves and two memory retries bring the total to 54 solve
attempts. Sizing probes and extra queues are counted separately.

A replay script can stop at a particular step. The driver uses the current task and process identity
to release it. The late OOM fixture reports an allocation failure itself. Task 40 stays alive until
the worker terminates it. A [Queue observer](../backend/pages/examples/lab_screen.rs) opens the
running job and checks its failure detail in the view shared by both windows. The notice must
show the request and limit, agree with the submitter's message and survive an engine restart.
The pressure exercise changes the readings for hold, freeze and stop. On Windows it repeats with
low Commit headroom and normal RAM. The active job must keep running and the next ordinary job must start. The full run separately simulates eight busy cores on a
16-core computer and checks that a nine-core job waits until they are released.

The full run also repeats 40 in an independent queue. The test process touches one 32 MiB buffer
after the worker measures its baseline. Require an observed working-set increase of at least 18 MiB.
The test build scales the measured increase by 512 for the memory decision and records both values.
The message must report a lower bound because this run supplies no solver request. This exercise
checks sampling and termination without allocating gigabytes.

## Physical computers

Use two matching checkouts, a trusted non-interactive SSH alias and a Mac helper with Python and
Rust. Both computers need a private temporary filesystem. Use Git to put the same version on both.
Prepare the helper in its own checkout first.

```text
python3 tools/check_scenarios.py --build-only
```

Replace ALIAS with the trusted host alias and CHECKOUT with the remote repository path, absolute
or relative to the login folder. Use a path without spaces. No files are installed in a normal
runner home. The supervisor uses a separate SSH session so that dropping the test bridge does not
cut off cleanup.

If the alias needs a separate OpenSSH configuration, set `COMSOLQ_LAB_SSH_CONFIG` on the queue
computer to a trusted local file. The driver resolves relative paths from the launch directory
and passes the absolute path with `-F` to the supervisor and every bridge connection, including
reconnects. Leave it unset to use the normal SSH configuration. Both sessions require a known
host key and run without interactive prompts.

### T5 SSH replay

Run this on the queue computer for all 48 replay jobs over real SSH. Add `--group link` for
only the eight connection and recovery cases. COMSOL stays closed.

```text
py -3 tools/check_scenarios.py --run --ssh ALIAS --checkout CHECKOUT
```

### T5 real solves

**Ask before using COMSOL on another computer.** Confirm that the computers may solve together.
After approval, use the same alias in both places. This command runs jobs 01–38 on compatible
COMSOL installations. For the complete solver workload use a Windows queue host with a supported GPU.
Each host needs at least eight available cores, a 16 GB solver allowance and room for working
files above the disk reserve. Allow several hours.

```text
py -3 tools/check_scenarios.py --run --ssh ALIAS --checkout CHECKOUT --allow-remote-comsol ALIAS
```

The real phase creates Java cases from the repository's [standard models](../backend/engine/src/memory/MemoryCases.java)
and [sweep](agents/TipSweep.java). Jobs 01–10 use model fixtures in replay and Java in the real
phase. Check one static result, six modes or the full frequency series per model. Job 15 checks
the displacement against six increasing loads. Job 14 solves a saved model. Compare the reference tables at
eight frequencies. Use relative tolerance `1e-5` for the independent CPU solves on the two hosts
(11 and 12) and `1e-6` for the GPU (13) and saved model (14) against 11.
Some scripts use `//RUN java-io` to wait for a
release file in the private test directory after solving or to produce a multi-block test export.
Waiting there exercises a live COMSOL process and is excluded from numerical performance claims.
The fault cases use replay only. Choose `mix`, `link` or `cutoff` for a single real group.

## Overnight runs

Start T6 in the background on a quiet computer. The default command stays local, uses replay
and leaves COMSOL closed. Allow eight hours **plus** the earlier checks and the final wave.

```text
py -3 tools/check_scenarios.py --run --full
```

```text
T3 project checks -> 48 replay jobs -> shuffled mix and fault cases
                  -> optional 38 real solves -> replay waves -> Windows idle measurement
```

The first phase runs `tools/builder/test.py run --full` once, and its failure stops the run.
Do not run T3 just before it for the same inputs.

For a shorter rehearsal, append `--soak-hours 0.25`. The driver starts waves for 15 minutes
and finishes the last wave. The other phases keep their usual duration.
For two computers, prepare the helper and append `--full` to the chosen T5 command without `--group`. Only the
approved [real solves command](#t5-real-solves) adds the optional solver phase. Its results
go to `solver/results.json` separately from the 48 replay jobs in `workload/results.json`.

## Evidence and limits

Reports go to a unique directory under `private/reports` or the parent chosen by `--output`.
Read `status.json` for the active step, outcome and exclusions. If a run fails, check `step`
and `error` there first. In the affected queue's directory, check `events.jsonl` for the last
completed action and `queue.log` and `helper.log` for the two sides of the connection.
Each queue also has snapshots of tasks, attempts, messages, files, machines, warnings and events.
The main workload saves hashes and label mappings in `results.json`,
the two inboxes, a timeline and the actual failure row in `failure-view.json` when task 40 is included.
Reports can contain local paths. Keep them private.

The test build uses the opt-in `test-lab` feature and a separate Cargo target directory.
It accepts the test transport only in fresh private homes beside copied binaries. Ordinary
builds keep the restriction on SSH from test homes. No system network setting changes.
After a failure the driver tries to stop only the private jobs and retains their homes.
Check the reported process identities before cleaning up an interrupted run. Use `--keep`
to retain successful runs as well.

The exercise does not cause real exhaustion, power loss or machine sleep. It does not install
login services or inspect pixels. Check actual hardware pressure, sleep and reconnect, and
[desktop layout](testing.md#visual-checks) separately. A replay result cannot certify physical
GPU operation or solver accuracy.
