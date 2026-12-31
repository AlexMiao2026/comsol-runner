# Roadmap

Each step ends with checks that can be repeated. A step starts when the one
before has passed its checks and the owner agrees. Requirement numbers are from
[requirements.md](requirements.md), questions Q1 to Q8 as well.

```text
 M0 plan --> frame --> M0.5 --> M1 Windows engine --> M2 both windows ----+
                                                  \-> M3 other computers +--> M4 daily use
```

## First development build

The tables below keep the original acceptance checks. The build covers M1 through M3 with some
checks still open. See [Testing the runner](../docs/testing.md) for repeatable checks.

The proposed [queue reliability plan](2026-12-31-queue-reliability/plan.md) covers interrupted
runs, file recovery, concurrent edits, wait reasons and finish times.

| Area | Evidence so far | Still to check |
|---|---|---|
| M1 Queue | Tests use a stand-in for COMSOL, including failures, stops and recovery. Scheduler tests cover 10,000 seeded queues. | Full crash and power-loss tests, live sessions, login recovery and memory pressure with unfamiliar models. |
| M1 Local COMSOL | On Windows, COMSOL 6.4 ran `TipSweep` on two CPU cores. All 32 values at eight frequencies matched the saved model run. The GPU run differed by at most 1.47e-9 relative to CPU in the restart test. | Wider model coverage. A controlled engine restart leaves the computer running. Sign-out and reboot need separate checks. |
| M2 Windows and Mac | Both windows build. The three Mac example pages were inspected at 960 by 600 and 1440 by 900. | Inspect the current Windows build, exercise controls on both desktops and measure idle and day-long use. |
| M3 Helpers | Two local processes with separate homes exercised the bridge, forwarded commands and transferred files with a stand-in solver. | Real SSH setup, helper installation, sleep, network loss, remote COMSOL and simultaneous solves. |
| M4 Daily use | No project migration has been measured. | Compare a real sweep, then record two weeks of use before changing defaults. |

**Performance remains open.** R8 requires every panel query to finish within 50 ms with 12,000 jobs.
The database check reports median and maximum SQL times and flags repeated queries with any sample
over 50 ms. It reports startup separately. Measure actual panel queries, engine work and window costs
separately using the [performance checks](../docs/testing.md#performance).

**Windows replay checks.** For [R12](../docs/testing.md#guide-only-replay-on-windows), an agent using
only the guide handled a simulated failure, removed the test fault and fetched tables and images for
all three lengths. For [R16](../docs/testing.md#helper-and-page-checks), with 300 runs waiting in one
batch, a CLI priority change reached the watched Queue page within three seconds. This checks the
Rust page before desktop drawing. Running files from two unrelated projects remains a separate check.

## M0 Plan and design (done)

| Result | Where |
|---|---|
| requirements, design, roadmap | this folder |
| the five pages to click through, on simulated data | [`design/index.html`](../design/index.html) |
| database, tried out with 12,000 jobs | [`backend/engine/database/`](../backend/engine/database/README.md) |
| guide, commands and example script for agents | [`docs/agents/`](../docs/agents/README.md) |
| script that runs a model file, tried out | [`RunModel.java`](../backend/engine/src/runs/RunModel.java) |
| memory of 32 standard cases on Windows, tests at the limit, and of reading what a solver asks for | [`memory-cases.csv`](../backend/engine/src/memory/memory-cases.csv), [note](../research/notes/memory.md) |
| research | [`research/`](../research/README.md) |

The owner reviewed the pages on 2026-12-22. See Q8 for command access and Q6 for optional hooks.
Live session delivery needs separate verification. Check Q1 before remote solves.

## Frame of the code (done)

| Result | Checked on 2026-12-22 |
|---|---|
| [Three blocks](../ARCHITECTURE.md), and in each of them one folder for each page | `tools/check.py` finds no page that uses another one, and no window that uses the engine (R24) |
| One way through all blocks: the state of this computer, its limits, pausing the queue, undo | On Windows an engine was started from the window, changed by window and by command, ended and started again. Each side showed what the other had changed. On the Mac the same went through the Swift side of the window, without showing one. |
| The window on Windows (Tauri) and on the Mac (SwiftUI), both with the example | Compared with the design, on Windows at four sizes, on the Mac at two and drawn off screen. On Windows, 8,061 texts have at least 12 px and a contrast of 5.0:1. |

The window and command can start the engine directly. Login setup is optional.

## M0.5 Whole batches and the cost of updates (done)

The M0.5 cases and `py -3 tools/check.py` passed on Windows on 2026-12-23.
See the [testing guide](../docs/testing.md) to repeat them.

| Work | Checked on Windows |
|---|---|
| Keep active submissions and those with one of the 60 most recent ends among latest runs. Include every latest run of each selected submission. | The first run failed. The CLI failed filter found the batch with 99 done and 1 failed, then with 98 done, 1 running and 1 failed. In both cases JSON returned all 100 current IDs once each, with no unrelated or superseded runs. Older history remains part of R19. |
| Refresh only the parts that changed. | Reads cause no broadcast. A change and its undo reach watchers. A two-second pulse samples the computer without reading jobs or files again. CPU samples stay two seconds apart even with no watchers. |
| Compare debug builds with 12,200 jobs and 92,391 files. | In one comparison, idle engine CPU time over 5 seconds fell from 218.75 to 15.62 ms. The median of 15 warm `files J1 --json` calls fell from 305.30 to 101.83 ms. Background load varied, so these timings are indicative. The 50 ms query limit in R8 remains open. |

## M1 Engine and commands on Windows

For a first job see the [command guide](../docs/agents/README.md). Use `wait` or `inbox` even if
optional external notifications are enabled. When measuring model size, COMSOL can buffer its log.
In a Windows test an iteration had already run when the first size appeared. Check `solverWorkSeen`.

| Step | Work | Check |
|---|---|---|
| 1 | **Passed.** [Isolated Windows restart check](../docs/testing.md#windows-engine-restart) with one local COMSOL run. Login setup stays in step 11. | The first engine exited at 100 Hz. A second engine found the same live run at 100 Hz, saw 400 Hz and recorded a clean exit. |
| 2 | A stand-in for COMSOL that replays recorded logs quickly | All tests of the engine run without COMSOL in under a minute. |
| 3 | The other commands that only touch the queue: `submit`, `show`, `set`, `move`, `stop`, and `pause` for single jobs | The same `submit` twice gives one job. Ending the engine during 100 changes loses none that was confirmed. Claude Code and Codex both reach the engine from their own terminal, Codex with its rule (Q8). |
| 4 | [Scheduler](design.md#scheduling) and simulated queue | In 10,000 random queues no limit is passed and only one job holds each GPU. Check that blocked jobs keep their place, Cutoff stops only necessary runs, interrupted jobs retry from scratch and previews change nothing. |
| 5 | Real runs of scripts and model files: compile, start, read the logs, collect, check, stop, kill | `TipSweep` runs on the processor and on the GPU. Its solved model, handed in as a model file, gives the same table. A missing file, a wrong parameter and a forced stop end as [problems.md](../docs/agents/problems.md) says. No COMSOL process is left. |
| 6 | [Memory](design.md#memory): the estimate, measuring waiting models, reading what the solver asks for, caps, freezing, one more try | 20 models the runner has never seen, too large to run together, go through without disturbing another program. One that asks for more than is free is ended within two minutes and gets through at its second start. One with an estimate four times too high runs. A run with a deliberately low booking is frozen and gives the same numbers as without. After a restart of the engine the caps still hold and can be changed. |
| 7 | [Messages](design.md#how-an-ai-agent-controls-the-runner): one for everything handed in together, `wait`, `inbox`, `--tell` | A batch of 10 with one failure makes one message, after the last run. So do ten files of which one is too large for every computer, and the message says how much its solver asked for. A batch whose first two runs fail alike is paused and asks once. A run that hangs while the others wait for it is reported. An engine ended between the last run and the message sends it after its restart, once. |
| 8 | Waking idle sessions: Claude Code with `comsolq wait` in the background, and with the hook if the owner agrees (Q6); Codex with `codex queue` | A session of each, made for this test, goes on by itself after a job of 3 minutes and one of 3 hours, also with its window in the background. A closed one gets the message at its next start. The rest of the [list](../research/notes/agent-messages.md#to-try-with-sessions-made-for-it). |
| 9 | Files: one folder for each job with its five kinds, `fetch`, `files`, `clean` | Cleaning one kind of three jobs deletes exactly the files that were shown before, and `undo` brings all of them back. Unfinished jobs, other projects and everything outside the job folder stay, also where a link points to it. A cleaned job can be run again. |
| 10 | Measuring COMSOL apart from other programs, the six checks, progress and time left | Another program takes 8 cores. Within a minute new starts respect the reduced capacity. Every check rings on a prepared bad run and stays silent on a good one. |
| 11 | Start at login, `engine install`, logs, daily copy of the database | After signing out and in, the queue goes on. A crashed engine comes back, one stopped by command stays off. |

For step 6 also test a missing request, an unsupported solver and a request below the later peak.
Verify the fallback in [Memory](design.md#memory), including a safe stop under pressure, the source of
the booking and a failure message that gives only known numbers.

**Done when** R2 to R6, R8, R10, R12, R13, R15 to R18, R21 and R22 pass on Windows by command and N2 to N9
hold there. R12 is the test that counts most: an agent that has read only
[the guide](../docs/agents/README.md) gets its results without help.

## M2 Both windows

Update and agree on the interactive HTML draft first. Check both real windows at normal and narrow
widths, including the Mac at its minimum width. Use Liquid Glass where appropriate on macOS 27.
Use sample jobs or a stand-in on the Mac. Solving there belongs to M3.

| Step | Work | Check |
|---|---|---|
| 1 | What the design can do and the windows cannot yet: dragging, changing in place, several jobs at once, stopping, cleaning. Both windows get it at the same time. | For each row of the [table](../docs/agents/commands.md#the-pages-as-commands), page and command have the same effect. A change made by command shows in the window within 3 seconds, and the other way round. |
| 2 | Launch from the Windows Start menu or Mac Applications folder | Closing the window or ending the app does not touch any job. |
| 3 | Compare idle cost in the foreground and hidden, then keep open for a day of work | Record CPU, GPU, memory and disk activity for each window and engine separately. Memory stays level and hidden windows stop drawing. |

**Done when** R7, R9, R11, R14 and R18 to R20 pass in both windows on Windows and the Mac.

## M3 Other computers join

First the Mac. Check Q1 and ask before each COMSOL test on another computer. The queue connects
to a registered helper. Adding a computer can involve installation, so review the
[setup commands](../docs/agents/commands.md) first. The checks below require real computers.

| Step | Work | Check |
|---|---|---|
| 1 | `ssh mac comsolq bridge` from Windows, by an address that works from everywhere. The helper passes on what window and command on the Mac ask for | Windows reads through it what the Mac has. The window on the Mac shows the queue of Windows. The connection comes back by itself after the Mac has slept, and after it was in another network. |
| 2 | "Add a computer": copy the program there, find COMSOL, let the system start the helper | The Mac is added with a name and an address, and nothing is done there by hand. After it was switched off and on, the helper runs again. |
| 3 | Runs on the Mac | Two small jobs show that a class compiled on Windows runs there, and that parameters, the gentle stop, the kill and freezing work as on Windows. |
| 4 | The standard cases for memory on the Mac, about half an hour | A run that needs more than booked is frozen or ended before the Mac runs short. It is clear whether the Mac can also [show early](../research/notes/memory.md#on-the-mac) what a solver asks for. |
| 5 | Files both ways, checksums, clock difference | A job submitted on either of the two runs on either. Its folder is on Windows afterwards, and gone from the Mac. |
| 6 | Lost connections | The network is cut for 10 minutes during a run. Afterwards nothing is missing and nothing is there twice. |
| 7 | Both solve at once | No licence message. |

**Done when** R1 and R23 pass: both computers print the same list, and every job can run on both. With the
Mac included, R10, R21, R22 and N1 pass as well.

A third computer is added in the same way, once there is one. With another system than these two the program
has to be built for it first. Whether three may solve at once depends on the [licence](design.md#licence).

## M4 Daily use

| Step | Work | Check |
|---|---|---|
| 1 | One real project moves over: `//RUN` lines in its scripts, the line for its `AGENTS.md` | A sweep that was run before gives the same numbers through the runner. |
| 2 | Two weeks of normal work | List of false warnings, wrong time estimates, memory bookings that were too small, and jobs that had to start more than once. |
| 3 | Limits and rules are adjusted with these numbers | The measurements in [`research/`](../research/README.md) are repeated and are not worse. |
| 4 | The other projects follow | Their `AGENTS.md` point to the runner. |

## Later, only if needed

- Reading the 243 recorded logs when the runner is installed, so that the first estimates of memory and time
  come from the owner's own models. Proposed on 2026-12-22, not decided. Without it the runner starts with the
  [standard cases](design.md#standard-cases) and learns from its own jobs.
- Jobs that start when another one is done. Until then an agent waits and submits the next.
- Cleaning without being asked, such as solved models after 30 days.
- An MCP server. The commands cover the same.
