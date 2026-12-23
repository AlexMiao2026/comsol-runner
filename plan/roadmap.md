# Roadmap

Written 2026-12-22. Each step ends with checks that can be repeated. A step starts when the one
before has passed its checks and the owner agrees. Requirement numbers are from
[requirements.md](requirements.md), questions Q1 to Q8 as well.

```text
 M0 plan ---> M1 engine and commands ---> M2 app ---> M4 daily use
              on Windows                    \          ^
                                             \-> M3 other computers join
```

After M1 agents can already work with it on Windows. The app and other computers come on top without
changing the engine's rules.

## M0 Plan and design (now)

| Result | Where |
|---|---|
| requirements, design, roadmap | this folder |
| the three pages to click through, on simulated data | [`ui/index.html`](../ui/index.html) |
| database, tried out with 12,000 jobs | [`database/`](../database/README.md) |
| guide, commands and example script for agents | [`docs/agents/`](../docs/agents/README.md) |
| script that runs a model file, tried out | [`engine/RunModel.java`](../engine/RunModel.java) |
| memory of 32 standard cases on Windows, tests at the limit, and of reading what a solver asks for | [`engine/memory-cases.csv`](../engine/memory-cases.csv), [note](../research/notes/memory.md) |
| research | [`research/`](../research/README.md) |

**Done when** the owner has looked at the pages and agrees to M1. Four questions are open: the rule for
Codex (Q8) is needed for step 3 of M1, the hook (Q6) for step 8, the licence type (Q1) for M3. Nothing
waits for the page file (Q7).

## M1 Engine and commands on Windows

| Step | Work | Check |
|---|---|---|
| 1 | Smallest engine that is started by the system and starts one COMSOL run | The engine is ended and started again in the middle of the run. COMSOL goes on and is found again. **If not, the design changes here**, before more is built. |
| 2 | `AGENTS.md` for this folder: how to build, test and install. A stand-in for COMSOL that replays recorded logs quickly | All tests of the engine run without COMSOL in under a minute. |
| 3 | Database, messages, and the commands that only touch the queue: `submit`, `list`, `show`, `set`, `move`, `pause`, `stop`, `undo` | The same `submit` twice gives one job. Ending the engine during 100 changes loses none that was confirmed. Claude Code and Codex both reach the engine from their own terminal, Codex with its rule (Q8). |
| 4 | Scheduler, first compared with the simulated one of the pages | In 10,000 random queues no limit is passed, only one job holds the GPU, no later job delays an earlier one, and `--dry-run` tells what then happens. |
| 5 | Real runs of scripts and model files: compile, start, read the logs, collect, check, stop, kill | `TipSweep` runs on the processor and on the GPU. Its solved model, handed in as a model file, gives the same table. A missing file, a wrong parameter and a forced stop end as [problems.md](../docs/agents/problems.md) says. No COMSOL process is left. |
| 6 | [Memory](design.md#memory): the estimate, measuring waiting models, reading what the solver asks for, caps, freezing, one more try | 20 models the runner has never seen, too large to run together, go through without disturbing another program. One that asks for more than is free is ended within two minutes and gets through at its second start. One with an estimate four times too high runs. A run with a deliberately low booking is frozen and gives the same numbers as without. After a restart of the engine the caps still hold and can be changed. |
| 7 | [Messages](design.md#how-an-ai-agent-controls-the-runner): one for everything handed in together, `wait`, `inbox`, `--tell` | A batch of 10 with one failure makes one message, after the last run. So do ten files of which one is too large for every computer, and the message says how much its solver asked for. A batch whose first two runs fail alike is paused and asks once. A run that hangs while the others wait for it is reported. An engine ended between the last run and the message sends it after its restart, once. |
| 8 | Waking idle sessions: Claude Code with `comsolq wait` in the background, and with the hook if the owner agrees (Q6); Codex with `codex queue` | A session of each, made for this test, goes on by itself after a job of 3 minutes and one of 3 hours, also with its window in the background. A closed one gets the message at its next start. The rest of the [list](../research/notes/agent-messages.md#to-try-with-sessions-made-for-it). |
| 9 | Files: one folder for each job with its five kinds, `fetch`, `files`, `clean` | Cleaning one kind of three jobs deletes exactly the files that were shown before, and `undo` brings all of them back. Unfinished jobs, other projects and everything outside the job folder stay, also where a link points to it. A cleaned job can be run again. |
| 10 | Reading what the computer has, limits, measuring, live planning, the six checks, progress and time left | Another program takes 8 cores: the plan changes within a minute, and back afterwards. Every check rings on a prepared bad run and stays silent on a good one. |
| 11 | Start at login, `engine install`, logs, daily copy of the database | After signing out and in, the queue goes on. A crashed engine comes back, one stopped by command stays off. |

**Done when** R2 to R6, R8, R10, R12, R13, R15 to R18, R21 and R22 pass on Windows by command and N2 to N9
hold there. R12 is the test that counts most: an agent that has read only
[the guide](../docs/agents/README.md) gets its results without help.

## M2 App on live data

| Step | Work | Check |
|---|---|---|
| 1 | Tauri window around `ui/`, with `live-feed.js` | A change made by command shows in the window within 3 seconds, and the other way round. |
| 2 | Every action on the three pages through the engine | For each row of the [table](../docs/agents/commands.md#the-pages-as-commands), page and command have the same effect. |
| 3 | A single window, started from the start menu | Closing the window or ending the app does not touch any job. |
| 4 | One day open during real work | Memory of the window stays level. |

**Done when** R7, R9, R11, R14 and R18 to R20 pass on Windows.

## M3 Other computers join

First the Mac. Needs the licence type (Q1). Every COMSOL test on the Mac is asked for first.

| Step | Work | Check |
|---|---|---|
| 1 | The program built on the Mac, `ssh mac comsolq bridge` from Windows, by an address that works from everywhere | Windows reads through it what the Mac has. The connection comes back by itself after the Mac has slept, and after it was in another network. |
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
