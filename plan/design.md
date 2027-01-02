# Design

This design updates the original [requirements](requirements.md). See the
[interactive design](../design/app.html) on simulated data, the [database](../backend/engine/database/README.md),
the [example script](../docs/agents/TipSweep.java), the
[script for model files](../backend/engine/src/runs/RunModel.java) and the
[standard cases](../backend/engine/src/memory/MemoryCases.java) for memory. The architecture describes
[what works](../ARCHITECTURE.md#what-works) in the engine, command and both windows. Numbers come
from the [run history](../research/notes/run-history.md) and the [memory tests](../research/notes/memory.md).

## Overview

```text
 this computer (Windows)                              every other computer (Mac, ...)
 +---------------------------------------+            +---------------------------------+
 |  window, 4 pages       comsolq        |            |  window       comsolq           |
 |  for the owner         for AI agents  |            |  the same     for AI agents     |
 |         \                 /           |            |         \       /               |
 |          the same requests            |            |          the same               |
 |                  |                    |            |             |                   |
 |  ENGINE (Rust, in the background)     |  1 + N SSH |  HELPER (the same program)      |
 |  queue, plan, database, all files     |----------->|  no queue, no database          |
 |  starts and watches its runs          |    links   |  starts and watches its runs    |
 |                  |                    |            |             |                   |
 |               COMSOL                  |            |          COMSOL                 |
 +---------------------------------------+            +---------------------------------+
```

| Program | What it is | Does |
|---|---|---|
| `comsolq-engine` | Rust, without a window, started by the system | everything: queue, placing jobs, starting COMSOL, measuring, checking, files, database |
| `comsolq` | Rust, a command | sends one request to the engine and prints the answer |
| window | on Windows React in Tauri, on the Mac SwiftUI, with the [five pages](#pages) | shows the state and sends the same requests |

- **All logic is in Rust, once.** The engine decides and says why ("Waiting for the GPU on Windows.").
  How a page words and arranges the rest is a library that both windows and the command use. So all
  of them say the same, and a window only draws.
- **COMSOL depends on none of them.** Closing the window changes nothing. When the engine ends, its
  COMSOL runs go on, and the next engine finds them again.
- **One queue, on this computer.** It is the one that stays on, here Windows. The settings, the database
  and the files of all jobs are here.
- **Any other computer is an SSH address** in the settings. There the program works as a helper: it runs
  the jobs it is given and passes on what the agents there ask for. [More](#other-computers).

## How an AI agent controls the runner

```text
 AI agent                             engine                                      COMSOL
    |                                    |                                           |
    |-- comsolq submit Ring.java ------->|  checks it, copies the files into J142\   |
    |<-- J142, starts now, done 14:21 ---|                                           |
    |    (ends its turn)                 |-- starts each run when there is room ---->|
    |                                    |<- log, memory, files ---------------------|
    |<-- "J142 has ended: 24 done" ------|  once, after the last run                 |
    |                                    |                                           |
    |-- comsolq fetch J142 --to DIR ---->|  copies the results into the project      |
```

- **One command is one request.** `comsolq` hands it to the engine, prints the answer and ends. It needs
  no window, no network port and no key, only a terminal. So every agent that can run commands can use it.
- **The window sends the same requests.** What an agent does is on the page within 3 seconds, and what
  the owner does there counts for the agent's next command. Both pass the same checks.
- **Every action on a page has a command.** Queen and Jobs share the same job numbers and controls.

| Page | Commands |
|---|---|
| Queen | `submit`, `measure`, `list`, `timeline`, `show`, `wait`, `inbox`, `set`, `move`, `pause`, `resume`, `undo` |
| Jobs | `list`, `show`, `set`, `move`, `pause`, `resume`, `stop`, `again`, `undo` |
| Files | `files`, `fetch`, `clean` |
| Settings | `machine`, `recording`, `engine` |

- **The answer leads on.** Its last line names the next useful command. `--json` gives the same content in
  fields. [commands.md](../docs/agents/commands.md) has every command with its options and exit codes, and the
  [guide](../docs/agents/README.md) is what an agent reads first.
- **An agent changes only what belongs to its project.** The nearest folder with `AGENTS.md` or
  `comsolq.toml` sets the project root. The Git root and then the working directory are fallbacks.
  Other jobs need `--any`, and settings are for the owner. This guards against mistakes.
  All agents run as the same user.
- **Out of the sandbox.** According to its documentation, Codex runs its commands on this PC as another
  Windows user, whom the engine would refuse. One rule in the settings of Codex lets `comsolq`, and nothing
  else, run outside ([note](../research/notes/agent-messages.md#from-inside-a-sandbox)). Neither was tried yet.
  Claude Code has no sandbox on Windows.

An agent hands in its work and ends its turn. **It hears once, when everything it handed in together
has ended.** Ten files in one `comsolq submit` are one batch and make one message, after the last of
them. It hears earlier only if nothing of it goes on any more and the agent can change that. The queue
shows every run on the way.

```text
 batch J142, 10 runs                        its agent
 done, done, failed, done, ...              hears nothing
 the last run ends               ------->   "9 of 10 done, 1 failed", why, and what comes next
 nothing goes on without it      ------->   what has to be decided
```

### When it is told

| Message | Comes when |
|---|---|
| ended | everything handed in together is done, failed or stopped. If the owner stopped something, the owner's note is in it. |
| decision | the rest of a batch is held back because its first runs failed for the same reason, and no other run of it goes on |
| warning | every run that is going seems stuck. Waiting ones do not count, because they may wait for it. The very last run is also reported when it hardly converges, does not use its GPU or works on the disk. |

A run goes on when it solves and is not stuck, or when it waits and is free to start. The engine looks
at this after every change, not only when a warning comes up: a run can hang first, and the others end
later.

| Not reported | Because |
|---|---|
| a failed run, a question or a warning while other runs go on | it stands in the final message, or comes when the others have ended |
| more memory, a frozen run, another try, a move to another computer | the runner handles it |
| work that waits for the owner: a paused queue, computer or job, too little disk, a lowered limit; or for a computer that is offline | the agent cannot change it. The owner sees it in the queue, and it goes on by itself afterwards. |

`--tell first` adds one message after the first run, to look at its result before the others take
hours. `--tell each` brings one for every run.

```text
J142 has ended: 9 of 10 done, 1 failed, 42 min.
failed: J142.7 gap=0.9[mm] "did not converge at load step 18 of 24"
warning: J142.3 "Takes 1.8 times as long as usual."
next: comsolq fetch J142 --to DIR
```

### How it gets there

```text
 the message is saved together with its cause
      |
      |-- a `comsolq wait` of the session is open --> it prints the message and ends
      |-- the session is idle --------------------> it is woken
      \-- the session is closed ------------------> the next session of the project gets it
```

| Agent | How it goes on by itself |
|---|---|
| Claude Code | It starts `comsolq wait` as a background command and ends its turn. When the command ends, Claude Code goes on. If the owner agrees, a hook does this after every `submit`. |
| Codex | The engine puts the message into the session with `codex queue`. The end of a background command does not wake Codex. |
| any other | It calls `comsolq wait` with a time limit until it has an answer. |

- **The session** is known from a variable that both products set for the commands they run. A message
  for a session on another computer is delivered by the helper there.
- **Read** is a message when a `comsolq` command of its session has printed it. Every answer of
  `comsolq` begins with the unread ones, so none is overlooked.
- **Not twice:** what was read or delivered is not sent again. An engine that restarts goes on with
  the saved messages.
- **Only the runner's own words** are put into a session. A reason from a log is cut to one line and
  stands in quotation marks, because a log may contain anything.

What both products offer, with sources and what is still to be tried, is in the
[note](../research/notes/agent-messages.md).

## Life of a job

```text
 submit --> waiting ----> running --> done
   |         |   ^          |   \---> failed     the reason names the stage
   refused   |   |          |   \---> stopped    by the owner or an agent
             |   \- again --/         when its memory is not free or the computer restarted
             \----> removed           can be undone
```

**A batch** is what was handed in with one command: one file with many values, or many files, of
different kinds if need be. Each run is a job of its own. They share a number, one message at the end
and the copies of the input files.

**An experiment** groups runs of the same inputs across computers. In `FN8.2.1-W`, the
project chose `FN`, round 8, task 2 and parameter set 1. The queue adds `W` when a solve
is assigned to that computer. Until then it shows `FN8.2.1` and the requested placement.
Use [project keys](../docs/agents/commands.md#project) to let the queue number a sweep.
Compare numeric fields in order, so task 2 comes before task 10. Sorting for inspection
leaves the dispatch order alone. The J number distinguishes repeated runs on the same
computer and remains the only number for jobs without an experiment.

**Before it waits:** the engine [checks the script](../docs/agents/script.md#what-submit-checks) and
compiles it once, also for a batch of 60 runs. A script that cannot work is refused within seconds
instead of failing after hours in the queue. A model file is opened once instead, which takes about
20 seconds.

**While it waits** a new setup is measured: COMSOL builds its mesh, which gives a first estimate of its
[memory](#memory). The owner, an agent or the runner can pause it. Others then pass it.

**While it runs** the engine watches memory use. If it sees an early solver request that does not
fit, the run is ended and waits again with a larger booking. Later it can be frozen when
memory gets short: it keeps what it has solved and goes on afterwards. The queue says "paused" for a
frozen job as well.

| Stage of a run | What happens | Passes when |
|---|---|---|
| start | COMSOL starts with its own preferences, temporary and recovery folders and builds the model | the first step begins |
| run | steps are solved, results are written | the script printed `ALL DONE` |
| collect | the files are sorted into the [job's folder](#files), the solved model only if it is wanted; from another computer the folder moves here | all copies have the right checksum |
| check | the listed files are opened, then `job.json` gets times, peak memory and checksums | none is missing or empty, tables hold numbers, images are not blank |

A job submitted with `again` gets a new number and remembers which run it replaces. `wait` and `fetch` of a
batch then use the new run.

COMSOL's exit code and status file are recorded but not believed. In the tests the exit code was 0
after a failure, and the status file said `Error` after a success.

### Any COMSOL file

What is computed does not matter to the runner. It needs five facts, and takes them from a
[script](../docs/agents/script.md) or from a
[model file](../docs/agents/script.md#a-model-file-instead-of-a-script):

| Fact | Script (`.java`) | Model file (`.mph`) |
|---|---|---|
| kind of job | `//RUN kind` | its study: eigenfrequencies, frequencies or other solves |
| number of steps | `[steps]`, printed by the script | the values in the study, counted by COMSOL |
| output files | `//RUN out` | all its tables and exports |
| use of the GPU | `//RUN gpu ok` | its solver is cuDSS |
| memory of a first run | [an estimate, then what its solver asks for](#memory); `//RUN memory` sets a minimum | the same, without a minimum |

Model files are run by a script of our own, [`RunModel.java`](../backend/engine/src/runs/RunModel.java). It sets the
parameters, solves the chosen study and writes every table and export into the job's folder.

The engine reads two files while a job runs: the output of the process, where printed lines appear,
and COMSOL's own log, where solver steps appear.

## Scheduling

The [scheduler](../backend/engine/src/schedule/mod.rs) decides what can start now. The engine alone
applies those decisions. A preview, including `--dry-run`, never starts or interrupts a run.

1. Try Cutoff, High, Medium (default), then Low. Within a priority use submission order unless
   changed with `move` or by dragging a waiting row. Skip paused jobs. A paused queue starts
   nothing and interrupts nobody.
2. **Any computer** considers every eligible connected computer. A fixed target considers only
   that computer. Check limits, current use, cores, RAM, Windows commit, GPU and GPU memory.
   Skip computers that are paused, unreachable, short of disk or below 10 % free memory.
3. Start a job that fits and use the remaining capacity for the next decision. A job that cannot
   start keeps its place. Try later jobs of the same priority, then lower priorities.

**Next up** uses a separate pass over the same waiting jobs in priority order. Give each eligible
computer its full capacity once, as if its active runs had finished. Show the jobs that fit together
on each computer. The preview assigns no times, reserves no resources and leaves each job's target
unchanged. Every actual start depends on the resources free at that moment.

### Cutoff

Try free capacity everywhere the job can run first. If that fails, check whether stopping ordinary
runs on one eligible computer would suffice. Consider Low before Medium before High, newest
submission first within each priority. Keep only stops needed to make room. Another Cutoff is
never interrupted. If no computer can make room, leave every run alone.

Protect the capacity needed for the change while the selected runs stop. Wait for confirmation
before reusing their resources. Other jobs can use the remaining capacity. Keep each stopped
attempt in history with its actual times, computer and slots. After the Cutoff ends, interrupted
jobs compete again at the same priority and place. They lose their progress and start from
scratch under the same job numbers. A stop by the user cancels the retry.

### When to check again

| Something changes | Example |
|---|---|
| the queue | a job is submitted, moved, edited, stopped, or ends |
| the owner's settings | limits, GPU on or off, pause |
| **other programs** | they take or free a core or a GB, as an average of the last minute |
| a solver has asked for its memory | 16 GB were booked, it asks for 4: another job fits beside it |
| a running job | it needs longer or less than expected, or more memory than booked |
| the connection | the Mac disappears or comes back |

What COMSOL may use is the owner's limit, or less when other programs leave less. A running solve
keeps its computer and cores until it ends.

### What a computer has, and what COMSOL may use

At every start, and whenever another computer connects, the engine reads from the system what the
computer has. The owner then sets how much of it COMSOL may use, in the settings or with
`comsolq machine`. A third computer is treated like these two:

| | Windows has | Mac has | Proposed at first | The owner may set |
|---|---|---|---|---|
| cores | 24 | 18 | all | 1 to all |
| memory | 64 GB | 48 GB | four fifths | 2 GB to all |
| GPU | RTX 4090, 24 GB | none that COMSOL can use | on | on or off |
| free disk | read every minute | the same | keep 10 GB free | any amount to keep free |

- A new limit counts for the next job that starts. Running jobs keep what they have.
- If a computer has less than before, a higher limit is lowered to what is there.

### What a job gets

| Kind | Windows | Mac |
|---|---|---|
| sweep | 16 cores with the GPU, else 8 | 12 cores |
| eigen | 4 cores | 4 cores |
| load | 8 cores | 8 cores |
| images | 2 cores | 2 cores |

| Estimate | This setup ran before | Other runs of the batch are done | New |
|---|---|---|---|
| [memory](#memory) | 1.3 times its highest peak | the same, from those runs | an estimate, then 1.3 times what its solver asks for |
| time | median of the earlier runs | median of those runs | 10 minutes, shown as a guess |

- A setup is project, script and parameters. Runs with and without the GPU are kept apart, because
  the GPU more than halves the RAM a larger sweep needs.
- Everything can be fixed by hand: machine, cores, memory, GPU off.

### The GPU

- One job at a time, only when its script says `gpu ok`, and only while the owner allows it. Cores
  are booked as well: the GPU only takes over one part of the solve.
- It must have room: 1.3 times the GPU memory of earlier runs, or of similar models that ran on it,
  has to be free. Other programs hold about 4 GB on this PC. Without such runs it is tried.
- A model that does not fit ends with an error in the first step. It is queued again once without the
  GPU, and later runs of this setup start without it.
- On this PC thin parts fit up to about 900,000 unknowns, compact ones up to about 370,000.
- It saves RAM, but Windows has to [reserve](#the-whole-computer) more. A thin part with 676,611
  unknowns used 3.8 GB of RAM instead of 9.4, but 16.1 GB were reserved instead of 10.6. So of what
  its solver asks for, the part on the card is not booked as RAM.
- Windows does not tell how much GPU memory each program uses. Because only one job uses the GPU,
  the rise of the total since its start is taken as its use.

## Memory

COMSOL must never run out of memory, and must never take it from the owner's other programs. Before a
new model runs, nobody can say exactly what it needs. As soon as the mesh is built, COMSOL tells its
number of **unknowns**, the values it solves for at once. But of two models with the same number one
may need 70 times as much as the other: shape, kind of study and solver count as well. An estimate
sets the first booking. A solver may reveal its request a minute or two after the start, before the memory
is filled. The peak can still be higher. Tests are in the
[note](../research/notes/memory.md).

```text
 submitted        mesh is built       solver asks              first solve over    ended
     |                 |                   |                         |               |
     v                 v                   v                         v               v
 ran before:      new: a rough        it reserves all it        checked again;   its peak counts
 1.3 x its peak   estimate, only      needs at once.            on the Mac the   for the next run
 new: 16 GB       for the order       Booked: 1.3 x that.       first real       and for similar
                  of the queue        No room: ended, waits     number           models
                                      with the right number
```

### The estimate

It counts until the solver asks. The first source that exists is taken. The booking is 1.3 times the
estimate, in whole GB, at least 3.

| Source | Enough on the recorded runs |
|---|---|
| the highest peak of the same setup | 147 of 148 |
| the same script with another size, scaled | 52 of 56 |
| the highest peak of the same kind of study at a similar size, scaled | 19 of 19 |
| the [standard cases](#standard-cases), for the shape that needs the most | 4 of 5 |

For 80 recorded models, each treated as new, this was enough in 75 and booked 852 GB together. 16 GB
for each was enough in 70 and booked 1,280. What is not booked is room for other jobs.

**An estimate never refuses and never ends a job.** Two of these models ran well although the estimate
was more than COMSOL may use on any computer; from the standard cases alone it would have been seven.
A job with such an estimate books all that COMSOL may use. So it starts alone, on the computer with the
most memory. The same holds for every booking: if 1.3 times a number is more than COMSOL may use, but the
number itself is not, the job gets all of it.

`//RUN memory 24` sets a minimum. `--memory 24` fixes the booking, unless the solver asks for more.
Every job says where its booking comes from, for example "from 7 earlier runs plus 30%".

### What the solver asks for

If no request is visible or the platform or solver does not support this check, keep the estimate
until a measured peak is available. Always track actual use, raise the booking as use grows and apply
the [whole computer limits](#the-whole-computer), even during the first solve. If memory runs short,
stop and requeue as below. Report a refused allocation as a lower bound and name its source.
An absent signal alone says nothing about whether the job fits.

A direct solver first plans its work. Then it knows how much memory it needs, and has Windows reserve all
of it at once, before it fills it. Once the number of unknowns is known, the engine looks at the run four
times a second. **The solver has asked when the run reserves more within one second than all the RAM it has
in use,** and at least 3 GB. One second later the number is read.

| The number | What happens |
|---|---|
| fits into its booking and what nobody has booked | The run goes on. Its booking becomes 1.3 times the number, or all that is free. A setup that ran before keeps its booking if that is higher. |
| does not fit | The run is ended there and waits with 1.3 times the number. One or two minutes are lost. |
| stays unknown, because Windows refused it or the run filled the free room before | The same. It counts as more than what was free. |
| does not fit a second time | The next start gets the whole computer. |
| is more than COMSOL may use there | The job moves to a computer where COMSOL may use more. If not, it has `failed`: "Too large for every computer: its solver asked for 62 GB. COMSOL may use 52 GB on Windows and 36 GB on the Mac." |

- A job starts at most three times on one computer. If only other programs are in the way, it waits for
  them.
- If the solver asks for more later in its first solve, the table applies again.
- The number is kept. The waiting runs of the same file use it too. If it is too large, they fail with it,
  and so does the same model handed in again, without a start. Other files of the batch go on.
- **On the disk.** If the solver needs more than all the RAM of the computer, COMSOL lets it work on the
  disk, and the log says `PARDISO is switching to out-of-core mode.` What it asks for then counts like any
  other number. The run takes several times as long, so the job gets a
  [warning](#checks-while-a-job-runs).

**Until its first solve is over,** a run may reserve all that Windows can still give, except what the other
runs have booked and not taken yet, and 4 GB for other programs. With less, Windows would refuse the
request, and nobody would see the number.

Tried out on Windows with 20 models that need 3 GB or more, a part from real work among them. The request
was seen in 16 of them, 2 to 28 s after the number of unknowns. In the end these needed 0.90 to 1.44 times as
much, so the booking was enough for 15. Of the other four, three needed less than 4 GB and one 7.3. With room
for only 6 GB, a model that asked for 9.8 was ended after 31 s, and its second start was enough.

### When the first solve is over

COMSOL's log then names another step after its first `Matrix factorization`, or the first step of the job
has ended. The booking is checked again: 1.3 times the most the run has reserved. On the Mac it is 1.7 times
the most RAM it had in use. The Mac does not show what a solver asks for, so there this is the first real
number. The same holds for a solver whose request was not seen, as in small and 2D models.

On 77 recorded models this was enough in 73 and booked 611 GB, the estimate in 72 with 828 GB. None of
them would have been refused.

When a script solves a larger model later, COMSOL's log shows a larger number of unknowns. Then both
happen once more.

### A model that never ran

| Situation | What happens |
|---|---|
| It can start at once | It starts with 16 GB booked. If the estimate is higher, the booking grows into what is free. Only the solver's number lowers it. |
| It has to wait | It is measured meanwhile: COMSOL builds the mesh with 2 cores and 4 GB, says the number of unknowns and is ended. At most two at a time, each for at most 10 minutes. |
| It is a batch | Of one file with many values the first and the last run are measured, and the larger one counts for all. Of several files each one is measured. As soon as the solver of one run has asked, its number counts for the waiting runs of the same file. |
| It solves nothing, such as an export of pictures | There is no number to wait for. The first run keeps 16 GB, later ones get what it really used. |

A mistake in the script or its parameters shows up while it is measured, before the job has waited for
hours.

### A run that needs more than expected

After its first solve Windows holds each run to its **cap**: the booking plus an equal share of what
nobody has booked. All caps together never exceed what COMSOL may use. They are renewed when a job
starts or ends and when other programs change.

```text
 uses more than booked  ---> its booking grows with it, nothing new starts in that room
          |
 90 % of its cap, and   ---> frozen: it keeps what it has solved and uses no processor.
 other runs are going        Its booking becomes 1.3 times its use. It goes on when all
          |                  bookings fit, or when no other run is left
          |
 reaches its cap        ---> COMSOL ends it with "Out of memory", nobody else is touched.
          |                  Queued again once with 1.5 times the memory
          |
 no computer has it     ---> failed, like a job that is too large from the start. The agent
                             gets the ways out: symmetry, a coarser mesh, an iterative solver
```

Tried out on Windows: a run that needed 5.8 GB and got a cap of 3 ended cleanly, and its neighbours
did not notice. A cap can be raised while the run goes on. A sweep frozen for 10 minutes gave the
same result to 13 digits. The time it was frozen does not count as running time.

### The whole computer

The owner may open a large program at any time, so the whole computer is watched every second too:

| Free | Reaction |
|---|---|
| under 10 % | nothing new starts |
| under 5 % | the newest run of the lowest priority is frozen |
| under 3 % | that run is ended and queued again |

- **Windows has two limits:** the RAM, and the memory it can still *reserve*. It reserves what a program
  asks for before it is used, and refuses when RAM and page files are full, 76.7 GB on this PC. Here this
  limit came first: 34.5 GB of RAM were free, but only 29.1 could be reserved. The engine keeps both
  numbers for each run, and both have to fit. People see RAM. If the other one is short, the
  sentence says so.
- **Page files are not counted on to grow.** Windows enlarges them, but not within the 40 seconds of the
  test.
- **The Mac has no caps** for a group of programs. There the engine looks every second, freezes, and
  ends a run itself, also one that fills the free room in its first solve. This is not tried out yet
  (M3).

### Memory recording

Queen and Settings show system RAM used, total RAM and memory pressure for each computer.
On Windows the pressure thresholds above use the lower of available RAM and remaining
commit capacity. The percentage shown is the fraction of physical RAM in use.

The queue saves readings every 5 seconds by default. The owner can choose 2, 5 or 10 seconds
or pause recording. Memory protection and current readings continue while recording is off.
The engine retains 25 hours. For older intervals the view keeps the original sample with the
highest pressure, breaking ties by RAM fraction and then time. The [recording command](../docs/agents/commands.md#recording)
reads the same settings and history.

### Standard cases

Something has to be known before the first job. [`MemoryCases.java`](../backend/engine/src/memory/MemoryCases.java)
builds a steel part in three shapes with 36,000 to 680,000 unknowns and solves it once, as a sweep
and for eigenfrequencies. The 32 results lie in [`memory-cases.csv`](../backend/engine/src/memory/memory-cases.csv):

| GB for a sweep with | compact part | thin part | 2D cross-section |
|---|---:|---:|---:|
| 100,000 unknowns | 2.9 | 2.0 | 1.2 |
| 250,000 | 7.5 | 3.7 | 1.7 |
| 500,000 | 17.5 | 6.9 | 2.5 |

- Agents find the whole table in [their guide](../docs/agents/memory.md). `comsolq measure` answers for
  one script or number.
- Every finished job adds a real model. The more there are, the less the standard cases matter. A new
  computer starts with the same ones.

## What is measured

| What | How often | Used for |
|---|---|---|
| what the computer has: cores, memory, GPU | at every start | upper end of the limits |
| processor, COMSOL and other programs apart | 5 s | live planning, checks, the bars in the settings, `usage.csv` of each run |
| memory of each run and of the whole computer, used and reserved | 1 s; a run in its first solve 4 times a second | what its solver asks for, caps, freezing, live planning, later estimates |
| GPU load and GPU memory (Windows) | 5 s | live planning, the GPU check |
| free disk | 1 min | no new job below what the owner wants to keep |
| COMSOL's log and the script's output | each new line | steps, iterations, unknowns, memory, GPU solver, a solver on the disk |
| sign of life of every other computer | 5 s | "No connection" after 15 s |

COMSOL windows opened by hand count as other programs.

### Progress and time left

1. The engine counts finished steps in the log and divides by the number the script printed as
   `[steps]`. A step is a frequency or parameter value (`Parameter freq = ...`), a solve or a
   picture, depending on the kind.
2. In a load job, COMSOL's percentage inside the solver counts toward the current solve only.
   For a stationary solve without a ramp, the last 1 % of the step waits for the solver to end.
   Setup and plotting percentages do not count. Without solver progress, earlier steps give an
   estimate of up to 90 % of the current step. Step times use the worker's observation time.
3. Without steps, it compares the elapsed time with earlier runs. Without those either, it shows
   the running time and says that no percentage exists.
4. The percentage never goes down. It stays at 99 until the files are checked.
5. Time left is a range that held for 9 of 10 recorded runs: 10 % around the middle once two steps
   are done, 13 % of the usual run time when only earlier runs are known.

Elsewhere COMSOL's own percentage is not used. In the recorded sweeps it was off by 38 points in the
median log, counted steps by 2.

### Checks while a job runs

The engine only warns. Whether to stop is decided by the owner or the agent. Memory is the exception:
there the engine [acts by itself](#a-run-that-needs-more-than-expected).

| Check | Warns when | On the recorded runs |
|---|---|---|
| Activity | no new log line and under 0.2 cores for 5 minutes | COMSOL was never idle for even one sample of 15 s in 49 recordings |
| Convergence | one solve reaches iteration 15 of COMSOL's 25 | rang in all 3 failed runs at half to two thirds of the log, and in 6 of 181 good ones |
| GPU | the GPU is booked, but the log does not say `Using cuDSS.` before the first step ends | not testable on old logs |
| Memory | after the first solve usage exceeds the current booking by more than 1 GB | 1.3 times the earlier peak was enough in 147 of 148 |
| Disk | the log says that the solver switches to the disk | 1 of 243 runs. It ended well after 27 minutes. In a test the solve took 5 times as long |
| Speed | a step takes 1.5 times as long as usual | 2 of 142 runs, which really took 3.1 and 3.5 times as long |

A warning has a title and an advice, comes once per run and kind, and stands beside the job in the queue.
When an agent hears of it is [further up](#when-it-is-told). After the run, a missing, empty or
blank output file makes the job `failed`.

## Stopping

| Way | How | Result |
|---|---|---|
| keep what is solved | the engine writes `Stop 100` into COMSOL's status file, as COMSOL documents it | the partial `.mph` is saved. It took 3 s in a small model and 29 s in the middle of a large step |
| kill | the process and all its children are ended | nothing is kept; under 1 s |

After 2 minutes without effect the gentle way offers the kill. A stop for a computer without a
connection is delivered when it is back.

## When something fails

| Event | Reaction |
|---|---|
| The script stops, the solver fails, a file is missing | `failed` with the stage, the reason and the last log lines. No automatic retry: it would fail again. |
| The memory is not free | [What the solver asks for](#what-the-solver-asks-for) decides in the first solve. When memory runs out later, the job is queued again once with 1.5 times as much, or without the GPU if the memory of the GPU was full. |
| The first two runs of a batch fail for the same reason | The rest is paused, otherwise 58 more would fail as well. If a run that is still going succeeds, the rest goes on by itself. If not, [the agent is asked](#when-it-is-told). A batch is held back only once: after `resume` it runs to its end. A model that is too large holds nothing back: other files may fit. |
| Three different scripts in a row fail on one machine | The runner pauses that computer and says so on its card in the settings: the cause is probably COMSOL or its licence. It takes jobs again when the owner switches it on. |
| The connection to another computer breaks | Its jobs go on. The page keeps the last state and says since when it is old. |
| The engine or a helper crashes or is updated | The system starts it again, and it finds its COMSOL runs. |
| A machine restarts while solving | The job is queued again once, at the front of its priority. |
| The computer with the queue is off | Nothing new starts. Jobs on the others finish and report later. |
| A machine sleeps | The engine keeps it awake while a job runs. If the owner puts it to sleep anyway, the pause is not counted as running time. |

## Engine

- **Only the system starts the engine:** a scheduled task at login on Windows, a LaunchAgent on a Mac.
  Neither needs administrator rights. `comsolq engine start` asks the system to do it. The reason: a
  program started over SSH ends with the connection, and COMSOL with it.
- **A stop by command lasts until `comsolq engine start`.** It also switches off the automatic
  start, which would otherwise bring the engine back as after a crash. The last line of `engine.log`
  says who stopped it and when. `comsolq engine` and `comsolq engine log` read that file, so they work
  without the engine.
- **Every COMSOL run is a group of its own** (a job object on Windows, a process group on the Mac),
  with its own output files and nothing inherited from the engine. So it survives the engine, and a
  kill leaves no child behind.
- **A run is found again** by process number and exact start time. A number alone could belong to
  another program by then. On Windows COMSOL itself holds a handle to its job object. That keeps the
  name of the object alive, so the next engine can change the run's memory cap or end it.
- **Installing:** `comsolq engine install` copies the programs to `~/.comsol-runner/bin/`, makes `comsolq`
  known to the terminal, puts the window into the start menu and starts the engine. An update does the
  same. Not into AppData: Windows keeps what packaged apps write there in a private copy, and the apps of
  both agents are packaged. The engine would not see what an agent has installed.
- **Waiting:** `comsolq wait` stays connected until there is a message for its session. The engine
  remembers what each session has read, so calling it again goes on where the last call ended.
- **The state** goes to the window as described under [Requests](#requests). With the 53 jobs of the
  example it is 52 kB, with 300 more waiting runs 244 kB, and the page then shows a change after 0.2 s.

## Other computers

```text
 this computer                                                              Mac
 ENGINE --- ssh mac .comsol-runner/bin/comsolq bridge --------------------> HELPER ---> COMSOL
        <-- what it has and uses, every step, the end of each run, -------
            and what the agents there ask for
        --- scp: original files there, the finished folder back here ---->
```

- **Adding one:** the owner gives it a name and an address, in the settings or with
  `comsolq machine add Mac --ssh mac`. The engine connects, reads what the computer has, looks for COMSOL,
  copies its program there and lets the system there start it. It works as a helper: the same program
  without queue and database.
- **The address** is what stands after `ssh` in a terminal, if that works without a password. The runner
  uses the names and keys in `~/.ssh` and keeps no secret of its own. Best is an address that works from
  everywhere: `ssh mac` works in the local network only, the Mac's name in Tailscale outside as well.
- **One management connection per computer and one SSH connection per running remote job.**
  The queue opens each connection to the registered address. The manager carries computer reports and
  commands from the helper. Each job carries its own inputs, progress, log updates, controls and results.
  They use separate SSH processes and TCP connections. Nothing opens a new network listener.
- **A dead connection** is noticed within 15 s by the missing sign of life, and SSH ends it within 45. The
  engine tries again by itself.
- **Runs there go on without it.** The helper writes every step into the job's `runner.log`. After a gap the
  engine asks for the lines it does not have yet, so nothing is missing and nothing counts twice.
- **Stop helper** in Settings closes the computer to new work immediately. The helper stops
  after current jobs and transfers finish. Only the owner on the queue computer can request this,
  cancel a pending stop or reconnect a stopped helper. A deliberate stop lasts across engine restarts.
- **Agents and the window there** send the same requests to the helper, and it passes them on. Without a
  connection agents get exit code 5, and `comsolq wait` goes on waiting.
- **On connecting** both sides compare version and clock. An older helper gets the new program first. Times
  from there are corrected by the difference.

## Access

A script runs with all rights of the user, so only this user may submit.

- No network port is opened. The socket is a file in the user's own folder, closed to other users, and another
  computer needs the user's SSH key. A web page in a browser can reach neither.
- An agent that may hand in scripts can do through them what its sandbox forbids. So the owner decides on
  the [rule for `comsolq`](#how-an-ai-agent-controls-the-runner), once for each product.
- COMSOL refuses that scripts read or write files with Java. A script that needs it says `java-io`,
  and only that job is started with `-Dcs.filepermission=full`. The saved preferences stay as they
  are.

## Licence

The type of a COMSOL licence decides on how many computers COMSOL may run at once, and whether one may
start it on another. The agreement does not mention automated use. Details are in the
[note](../research/notes/comsol-features-and-licence.md).

Check the licence before enabling computers. The scheduler considers all eligible computers together.
Ask the owner before running COMSOL on another computer.

## Files

**One job, one folder**, a batch as well. In it five folders, one for each kind of file:

```text
 project                      D:\comsol-jobs\J141\                                 project
 +--------------+  submit   +-----------+     +--------+     +----------+  fetch  +---------------+
 | Tip.java     |---------->| original\ |---->| other\ |---->| results\ |-------->| results/tip/  |
 | plate.mphbin |  copies   +-----------+     +--------+     | model\   |  copies | tip.csv       |
 +--------------+                            COMSOL works    | logs\    |         | field.png     |
                                             in it           +----------+         +---------------+
```

| Folder | Holds |
|---|---|
| `original` | the script or model file and its input files, as they were handed in |
| `results` | the files the script lists, and every other table, picture and animation it wrote |
| `model` | the solved model, if somebody wants to keep it; `partial.mph` of a failed or stopped run |
| `logs` | `comsol.log`, `runner.log` with what the runner did, `usage.csv` with processor and memory every 5 s |
| `other` | everything else. COMSOL works here, so compiled classes, status and recovery files stay here. |

- **The runs of a batch share `original`.** A 1 GB model is not copied 60 times. In the other four every
  run has a folder of its own: `J142\results\J142.4\tip.csv`.
- **`job.json`** beside them says what ran, with which parameters, where, how long and with which checksums.
  It stays when all else is deleted.
- **All folders end up on this computer.** A run on another one works in the job folder there. When it has
  ended, its folder moves here and is deleted there.
- **The owner chooses the job folder** of each computer in the settings. At first it is `D:\comsol-jobs`
  here and `~/comsol-jobs` on every other one. A new folder counts for new jobs.
- **A run never writes into a project.** `comsolq fetch` copies what an agent wants into its project, and
  the engine notes that it was fetched.
- **Nothing is overwritten.** A number is never used twice. When a run has to start again, the log of the
  first start stays as `comsol-1.log`.
- Folder names stay short: Windows programs commonly stop at paths of 260 characters.

The runner's own files are not among them: programs, database, its daily copies and `engine.log` lie in
`~/.comsol-runner/`, on every computer in the same place.

### The solved model

It is kept when somebody asks for it: with `--keep-model`, or with the tick "Keep the solved model" in the
queue, until the job ends. It is then called `TipSweep-result_store.mph`: by the owner's
rule that name marks a solved file worth keeping, and the owner decides which ones are.

COMSOL saves the solved model of every job, and the engine deletes it if nobody wants it. That is
simpler than telling COMSOL not to save: 9 of 10 recorded saves took at most 1 second, and without
it a failed run would leave nothing. What is saved of a failed or stopped job is `partial.mph`.

### Cleaning

The owner selects whole job folders, subfolders or individual files in one tree. File options
can narrow the selection by kind. Copying paths also works for active jobs.

- **Remove opens a modal dialog.** The engine previews the exact files. Review the paths,
  total size and warnings, then confirm or cancel. The engine checks the selection and files
  again before removal. A change requires a fresh preview.
- **By command**, use [`comsolq clean`](../docs/agents/commands.md#clean) with one `--file` per
  path and `--dry-run`. To confirm, repeat the selection with `--preview TOKEN` in its place.
  Whole kinds can also be selected with `comsolq clean J139 J141 model other --dry-run`.
- **It can be undone for 10 minutes.** Until then the files lie in `.trash` in the job folder, on the same
  disk, so deleting and bringing back take no time.
- **Results that nobody has fetched** are named before they go. An agent also has to add `--unfetched`.
- **Folders of jobs that wait or run** stay as they are.
- **Only the runner's own files:** what is in its database and lies inside the job folder. Links are not
  followed. Projects and fetched copies are never touched.
- **The job stays in the history**, with its parameters, times and peak memory. It can be run again: missing
  original files are copied from the project once more, provided they have not changed.

## Database

SQLite, opened only by the engine: tables, decisions and test results are in its
[README](../backend/engine/database/README.md).

## Pages

Both desktop windows follow the [app preview](../design/app.html) with Projects
between Jobs and Files. The sidebar lists pages and computers. Individual projects appear inside
Projects. Every page has a plain dark header without artwork.

| Page | Shows | What the owner does there |
|---|---|---|
| [Queen](../design/queue/queue.html) | A shared timeline, active jobs, queued jobs and a collapsible Finished section. The table includes start time, end time and elapsed time. | zoom and pan, change queue order and priority, pause the queue or open a job |
| [Jobs](../design/jobs/jobs.html) | A searchable list with its own status filter. The selected job shows its parameters, resources, progress and log. | reverse the list, inspect a batch run, edit a waiting job, stop or retry a run, show its files |
| [Projects](../design/projects/projects.html) | A searchable list and a detail pane like Jobs. The selected project shows counts by status, jobs and storage by category. | filter and sort projects, inspect a job, open Queen or Files filtered to this project |
| [Files](../design/files/files.html) | A sortable file list with name, type, project, job, category, size, creation time and last change. Tree keeps the folder hierarchy and folder totals. | search, sort by any column, switch views with the same selection, copy paths, show in folder, [remove and undo](#cleaning) |
| [Settings](../design/settings/settings.html) | Timeline options, memory recording and a card for each computer with connection details, usage and limits. | choose a range and sample interval, change limits or folders, control the GPU and new jobs, connect or remove a helper |

- **Files** opens a page of 100 files, starting with the newest job number. Global sorts and
  searches can read more folders. Times come from the stored copy on the queue host when the
  listing is read. A dash means the time is unavailable. Opening a folder from a job goes
  directly to Tree. Switching between Tree and List keeps the selection.
- **Project** shows the name given at submission with `--project`, or the project folder name by
  default. Choosing a project filters the counts, timeline and rows together. Ownership still
  follows the original project folder and computer.
- **Job queue** puts counts in the state filter beside the project picker. The Status column shows
  progress and a percentage for active jobs, a position for queued jobs and the outcome for finished runs.
- **History** assigns numbered slots to booked cores on each computer. The configured core limit
  hides runs entirely above it. Raising the limit reveals those runs again.
  The plot uses one row per concurrent job. A job keeps one bar even if it uses separate groups of
  slots. Hover to see the original slot numbers. A later job can reuse the row when the earlier one ends.
  The computer label compares booked cores with the configured limit, including jobs hidden by filters.
  Narrow bars keep the job ID even when the name no longer fits.
  A run keeps its slots from its recorded start to its end, or to now while running or stopping.
  A job stopped before starting stays in history without a bar. Zoom, pan and Live apply to all computers.
  Choose 15 minutes, 1 hour, 4 hours or 24 hours, or scroll over the timeline to zoom around the pointer.
  The initial range is 15 minutes. The window saves the current range, including custom wheel zoom,
  idle compression and visibility of RAM and Next up in `timeline-view.json`. It reopens at the live edge.
- **Timeline height** adjusts when you drag the line above Job queue. Drag between two computers to
  give one more space and the other less. Once the lower plot reaches its minimum, the upper plot
  can still grow. Use the up and down arrow keys on a line for small adjustments. The window saves
  each computer's plot height in `timeline-view.json`. Double-click either line to reset all heights.
- **CPU, GPU and Memory** show current use across the whole computer. A GPU meter appears on computers
  with a supported NVIDIA GPU. A missing or expired reading has a dash.
- **Last seen** marks a job on a disconnected computer. Its timeline and elapsed time stop at the
  last report. The running count excludes it. The yellow dot opens that computer in Settings,
  where the owner can reconnect the helper.
- **Show RAM bars** in Settings adds optional memory history on the same time axis as runs. Hover to compare computers at one position.
  Times without readings stay empty.
- **Compress idle** combines the busy intervals of all computers before filtering. It shortens only
  the gaps between them and the idle time up to Now. Each band takes at most 20 pixels or 2.5% of the
  history width, whichever is smaller. In All, idle time takes at most a fifth of the chart. Short
  gaps keep their actual length if they already fit. Runs share one scale, and each band still maps
  to its full time interval.
- **Now** always shows the current time. When looking back, the end of history has its own time label.
  Progress and the optional [Next up](#scheduling) preview occupy separate columns on the right.
- **Select a bar or row** to show one line of details under its row on Queen. Select it again to close it.
  A finished bar expands **Finished**. Peak RAM comes from the run report. A dash means no reading is available.
  Choose **Open in Jobs** for the full log and controls. The two pages remember their own filters and selections.
- **Right-click a waiting row** to change resources or priority for the jobs in that row. A **Next up** bar
  edits just that run, even when several runs share one row. Imported and interrupted attempts are read-only.
- **Move a waiting row** by dragging its handle or using the arrow keys there. The job takes the
  target row's priority. At a boundary, dropping after the last High row puts the job in High,
  while dropping before the first Medium row puts it in Medium. Click the handle to choose priority.
- **Without a mouse**, use the arrow keys on a handle to move a job or on a limit to change it.
- **A failed job** is counted in the queue header in red, and a click there shows only those. A warning stands beside the
  progress. Nothing else asks for attention.
- **Size:** on Windows it works down to a width of 400 pixels. Below 860 the page scrolls as a whole and a job
  takes several lines. The window on the Mac is at least 960 wide.
- **Closing the window** ends only the window.

### Requests

Windows, command and the pages of the design send the same requests. The design has a
[simulated engine](../design/shared/sample-engine.js) that answers them, and so shows how the real one has to
behave.

- **The state** goes to everyone who watches: at once, after every change, and at least every 2 seconds. After
  5 silent seconds the window says that the engine does not answer. Its fields are in
  [`backend/shared`](../backend/shared/src/lib.rs).
- **Updates** refresh only what changed. Keep sampling CPU every 2 seconds even without watchers,
  since each reading covers the time since the last sample. A pulse reuses the queue and folders.
  The current queue includes active submissions and those with one of the 60 most recent ends among
  latest runs. Each includes all its latest runs. The timeline loads older records in pages of 60.
- **A change** is answered with what happened, or why nothing did, and with the number for undoing it.
- **A preview** of `set` or `move` checks the proposed change without saving it.

| Request | With | Command line | Works |
|---|---|---|---|
| `pause` the queue | `paused` | `comsolq pause`, `comsolq resume` | yes |
| `inside` | `folder`: its files | `comsolq files J142` | yes |
| `machine` | `machine`, and any of `coreLimit`, `memoryLimit`, `gpuAllowed`, `diskKeep`, `paused` | `comsolq machine win` | yes |
| | `name`, `address`, `comsol`, `folder` | `comsolq machine win` | |
| `undo` | `number` | `comsolq undo` | yes |
| start the engine | nothing. The window does it itself, because no engine answers. | `comsolq engine start` | yes |
| `set` | `jobs`, and any of `priority`, `machine`, `cores`, `memory`, `gpu` (`null` means automatic) | `comsolq set` | |
| `move` | `jobs`, one of `first`, `last`, `before`, `after`, and optional `priority` and `machine` | `comsolq move` | yes |
| `pause` jobs | `jobs`, `paused` | `comsolq pause J142`, `comsolq resume J142` | |
| `stop` | `jobs`, `keep`: whether the solved steps are kept, and optional `note` for the agent | `comsolq stop` | |
| `again` | `jobs` | `comsolq again` | |
| `keepModel` | `jobs`, `keep` | `comsolq set J142 --keep-model` | |
| `clean` | `files`, `unfetched`, confirmation token in `preview` | `comsolq clean --file PATH --dry-run`, then `--preview TOKEN` | yes |
| `record` | `recording` with `enabled` and `interval` | `comsolq recording --on --interval 5` | yes |
| `connect` | `name`, `address` | `comsolq machine add` | |
| `helper` | `machine`, `connect` | `comsolq machine mac --reconnect`, `comsolq machine mac --stop-helper` | yes |
| `check` | `machine` | `comsolq machine check` | |
| `remove` | `machine` | `comsolq machine remove` | |

"Open folder" needs no request: the window knows the path, and `comsolq files J142` prints it.

## Code

The blocks of the code, who may use whom, and where a new part belongs are in
[ARCHITECTURE.md](../ARCHITECTURE.md).

The libraries, their versions and why they were chosen are in the
[note on Rust and Tauri](../research/notes/rust-and-tauri.md#decisions).
