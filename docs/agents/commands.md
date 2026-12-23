# Commands

Planned interface, not built yet. Everything on the owner's three pages has a command here, and both go
through the same checks in the engine. `comsolq help COMMAND` prints the part about one command.

| Page | Commands |
|---|---|
| [Queue](#page-queue) | hand in: [submit](#submit), [measure](#measure) |
| | follow: [wait](#wait), [inbox](#inbox), [list](#list), [show](#show) |
| | change: [set](#set), [move](#move), [pause and resume](#pause-and-resume), [stop](#stop), [again](#again), [undo](#undo) |
| [Files](#page-files) | [files](#files), [fetch](#fetch), [clean](#clean) |
| [Settings](#page-settings), for the owner | [machine](#machine), [engine](#engine) |

## Rules for all commands

| | |
|---|---|
| **Which job** | `J141` is a job. `J142` is a batch and stands for all its runs, `J142.4` for one of them. Every command that takes a job takes several: `comsolq stop J141 J142.4`. |
| **Yours** | The jobs of the project you are in. That is the nearest folder with an `AGENTS.md`, at or above the current one, or else the whole Git repository. `submit` prints its name. Changing others needs `--any`. |
| **Which computer** | Its name in the settings, or the beginning of it: `win`, `mac`, `"lab pc"`. |
| **`--dry-run`** | For every command that changes something: says what would happen, with the new start and end times, and changes nothing. |
| **`--json`** | The same answer as JSON, with the field names of the [page data](../../plan/design.md#panel-feed). |
| **`--as "Codex"`** | The name shown next to your jobs. Without it the runner uses the program that called it, such as Claude Code. Your session is known from the variable that this program sets for its commands. |
| **Answers** | If the runner has [told you something](README.md#being-told) that you have not read yet, the answer begins with it, after `message:`. Then comes the result. The last lines name commands: `next:` the most useful one, `undo:` to take a change back. No answer is longer than 10,000 characters; a shortened one names the command for the rest. |
| **Questions** | No command ever asks back or waits for a key. |

### Exit codes

| Code | Meaning | What to do |
|---|---|---|
| 0 | It worked. After `wait` and `fetch`: all jobs are done. | go on |
| 1 | After `wait`: all jobs have ended, at least one failed. After `fetch`: at least one failed. | `comsolq show ID --log` with a number from the answer |
| 2 | The command was refused. Nothing changed. | read the message, it names the reason |
| 3 | After `wait`: all jobs have ended, none failed, at least one was stopped or removed. After `fetch`: at least one was stopped. | if it was not you: do what the note says, without one ask before starting it again |
| 4 | Some jobs have not ended yet. | read the answer, then call `wait` again |
| 5 | The engine cannot be reached. | [problems.md](problems.md#the-runner-itself) |
| 6 | `wait` only: you are needed. There is a question about the rest of a batch, or a warning about the last run that is going. | [problems.md](problems.md#questions-to-you) |

## Page Queue

### submit

```text
comsolq submit SCRIPT.java [name=value ...] [options]
comsolq submit MODEL.mph   [name=value ...] [--study std1] [options]
comsolq submit A.java B.java plate.mph [name=value ...] [options]
```

Several files, or several values with `--each`, are one batch: one number, one folder, and
[one message](README.md#being-told) after its last run. The runs are numbered in the order you name them,
file by file. Parameters and options count for every file, and a parameter that one of them does not
have is refused. `comsolq show J142` says which run is which.

| Option | Meaning |
|---|---|
| `name=value` | A parameter of the script or model. Put it in quotes when it has brackets: `"length=60[mm]"`. The Mac's shell refuses it otherwise. |
| `--each "gap=0.4[mm],0.5[mm]"` | One run per value, numbered in this order. With several `--each`, every combination; the last one changes fastest. |
| `--runs plan.csv` | One run per line of a table. The first line holds the parameter names. |
| `--name "Tip sweep"` | A name to recognise it by. Default: script and parameters, or the first of several files and how many more. |
| `--priority high` | `high`, `normal` or `low`. Default: `normal`. |
| `--cores 8`, `--memory 24`, `--machine win`, `--gpu off` | Fixes a choice. Default: the runner decides, also written `auto`. Memory is in GB; the runner [finds out](memory.md) what a model needs, and books more than you fixed only if the solver asks for it. `--gpu on` means only with the GPU. |
| `--tell first` | When you are told: `end`, once when all have ended; `first`, also after the first run; `each`, after every run. Default: `end`. |
| `--study std2` | Which study of a model file to solve. Needed only when it has several. |
| `--keep-model` | Keeps the solved model, up to 1 GB, as `TipSweep-result_store.mph`. Without it the model is deleted when the job is done. Use it only when the owner wants the file. |
| `--again` | Runs it even if exactly the same work is already done. |

It checks the script and compiles it first, which takes 5 to 25 seconds. A script that would fail
anyway is refused with the reason, and nothing is queued ([what is checked](script.md#what-submit-checks)).
A [model file](script.md#a-model-file-instead-of-a-script) is opened once, about 20 seconds, to see
what it contains.

```text
$ comsolq submit TipSweep.java "hmax=2[mm]" --each "length=40[mm],50[mm],60[mm]"
J147 submitted: TipSweep, 3 runs, project fan-noise
first starts now on the Mac, last done about 14:23
next: start "comsolq wait J147" as a background command and end your turn
```

The `next:` line fits the program you run in. To Codex it says that the message comes by itself.

- The script or model and its input files are copied at this moment. Changing them later does not
  change the job.
- Work that is already waiting, running or done is not done twice. The answer names the job that has it,
  and a new batch holds only the runs that do not exist yet. `comsolq fetch J142 J151 --to DIR` brings
  both together. So repeating a `submit` does no harm. Same work means the same contents of script and
  input files and the same parameters. It runs again if results of the existing job were
  [deleted](#clean), or if you want the solved model and it was not kept.
- More cores or GB than COMSOL may use on that computer are refused. `comsolq machine` shows the limits.

### measure

```text
comsolq measure SCRIPT.java [name=value ...]
comsolq measure --unknowns 500000 --kind sweep
```

Estimates how much memory a model needs, without solving it. For a script or model file it builds the mesh
in a small run of its own, with 2 cores and 4 GB, and waits for it. That takes about half a minute
once it has started. For a number it answers at once. The right number only comes from the solver, when the
job runs. `--kind` is `sweep`, `eigen` or `load`, as in a
[script](script.md#comment-lines-above-the-class). Examples: [memory.md](memory.md#ask-the-runner).

### wait

```text
comsolq wait [J147 ...] [--for 25m]
```

Prints nothing until there is something to tell, then says it and returns. Without a job it means
everything your session has handed in.

| It returns | Exit code |
|---|---|
| when all these jobs have ended, at once if they already have | 0, 1 or 3 |
| when you are needed: there is a [question](problems.md#questions-to-you), or the last run that is going has a [warning you can act on](problems.md#warnings-while-a-job-runs) | 6 |
| after the first or after every run, if that was asked for with `--tell` | 4 |
| when the time of `--for` is over. It then says what runs and what the others wait for. | 4 |

```text
$ comsolq wait J142
J142 has ended: 9 of 10 done, 1 failed, 42 min, 27 files
failed: J142.7 gap=0.9[mm] "The solver did not converge at load step 18 of 24."
warning: J142.3 "Takes 1.8 times as long as usual."
next: comsolq fetch J142 --to DIR
```

- A failed run does not end it: the others go on.
- Call it again as often as you like. With a job number it repeats the end and an open question. A
  warning and the first result come only once, then it goes on waiting. Without a number it tells only
  what you have not heard yet.
- While jobs wait for the owner or for a computer that is offline, it goes on waiting.
- `comsolq wait J142.1` waits for one run of a batch. Any session may wait for any job.

`comsolq wait --wake` is for a [hook](../../research/notes/agent-messages.md#claude-code) that wakes
Claude Code: it ends with code 2 if there is something to tell that nobody has read, else silently
with 0.

### inbox

```text
comsolq inbox [--all]
```

What the runner has told your session and you have not read yet. The first session of a project also
gets what an earlier one, now closed, has not read. `--all` adds what was read in the last 7 days.

### list

| Command | Prints |
|---|---|
| `comsolq list`, or only `comsolq` | what runs and what waits, in the order of the queue, with parameters, computer, start and end |
| `comsolq list --ended --last 1d` | jobs that ended or were removed, newest first |
| `--mine`, `--project NAME`, `--state failed`, `--search TEXT` | limit the list. A batch is shown when one of its runs fits, also while others go on. |

```text
$ comsolq
2 running, 12 waiting, 4 done today, 1 failed today, all done about 15:36
     J141  Fan cover, dense sweep    mesh=coarse ribs=on,off    Windows, 16 cores, GPU   60 %, ends 14:32
     J143  Clip stiffness, 12 runs   gap 3 values, width 4      Windows, Mac             1 done, ends 15:10
  1  J145  Mount transmissibility    version=v2                 Windows, 16 cores, GPU   starts 14:32
  2  J146  Fan cover, full mesh      mesh=full ribs=on          Windows, 8 cores         starts 14:45
next: comsolq show J141
```

### show

| Command | Prints |
|---|---|
| `comsolq show J141` | state, percent, step, time left, parameters, computer and why, memory, [checks](problems.md#warnings-while-a-job-runs), files, and what others did to it |
| `comsolq show J141 --log` | also the last 40 lines of COMSOL's log and of the script's output; `--lines 200` for more |
| `comsolq show J141 --follow` | one line per change of stage and per 10 %, until the job ends |
| `comsolq show J142` | a batch with one line per run: number, script, parameters, state. With `--log` also the last lines of each failed run. |

```text
$ comsolq show J141
J141 running, 60 %, frequency 60 of 98, 5 to 6 min left, done about 14:32
Fan cover, dense sweep, project fan-noise, Claude Code, priority normal
FanCover.java mesh=coarse ribs=on,off
Windows, 16 cores and the GPU. Windows with the GPU finishes it first: 1.2 times as fast as the Mac.
memory 3.9 GB in use, 7 GB booked, from 7 earlier runs
checks: activity ok, convergence ok, GPU ok, memory ok, speed ok
results: 0 of 3 ready, folder D:\comsol-jobs\J141
next: comsolq wait J141
```

```text
$ comsolq show J150
J150 running, 2 of 4 done, 1 failed, done about 15:10
layout_01.mph and 3 more, project layer-stack, Codex, priority normal
J150.1  layout_01.mph  done, 4 min, 3 files
J150.2  layout_02.mph  failed: "The solver did not converge at load step 18 of 24."
J150.3  layout_03.mph  done, 5 min, 3 files
J150.4  layout_04.mph  running, 40 %, 2 to 3 min left
next: comsolq wait J150
```

### set

```text
comsolq set J146 [--priority high] [--cores 8] [--memory 24] [--gpu off] [--machine mac]
comsolq set J146 --keep-model
```

Changes a waiting job, or the runs of a batch that still wait. `auto` gives a choice back to the runner. A
running job keeps its cores and computer, because COMSOL cannot change them. `--keep-model` and
`--keep-model off` work until the job ends.

```text
$ comsolq set J146 --priority high --cores 8
J146 set to priority high, 8 cores
starts 14:26 instead of 14:41, done about 14:33
undo: comsolq undo 812
```

### move

| Command | Effect |
|---|---|
| `comsolq move J146 --before J145` | Changes the place in the queue. Also `--after J145` and `--last`, and together with `--machine`. The job takes the priority of its new place. |
| `comsolq move J146 --first` | To the front of the whole queue, also past other projects. What runs goes on; the job starts as soon as there is room. |

Going past jobs of others, or up to priority `high`, is for what the owner is [waiting for](README.md#rules).

### pause and resume

`comsolq pause J146` holds back a waiting job of yours, others pass it. `comsolq resume J146` lets it go on,
also when the runner itself has paused it. Without a job both mean the whole queue, which is for the owner.

### stop

| Command | Effect |
|---|---|
| `comsolq stop J141` | Removes a waiting job. Stops a running one and keeps what is solved. |
| `comsolq stop J141 --kill` | Ends it at once and keeps nothing. |
| `comsolq stop J141 --note "The gap must be 0.4 mm"` | Tells the agent that handed it in why. |
| `comsolq stop --mine` | Stops all waiting and running jobs of your project, also those of other agents. |

### again

```text
comsolq again J139 [--cores 4] [--memory 24] [--machine mac] [--gpu off] [--priority high] [--keep-model]
```

Queues the same script and parameters once more, with other settings if given. It solves from the beginning.
A running job is stopped first and keeps what is solved. This is also the only way to change the cores or
the computer of a running job.

The new job has a number of its own, which the answer names. If the old one was a run of a batch, the new one
takes its place there: `wait J142` waits for it as well, and `fetch J142` takes its files instead of the old
ones. So after `again J142.7` you may use either number.

### undo

`comsolq undo 812` takes back one command. Its number is in the answer to that command.

| Command | Can be taken back |
|---|---|
| `set`, `move`, `pause`, the removal of a waiting job | until the job starts |
| `clean` | for 10 minutes, always as a whole |

## Page Files

Every job has one folder, a batch as well. In it are five kinds of files:

| Kind | Files |
|---|---|
| `original` | the script or model file and its input files, as they were handed in |
| `results` | the files your script lists, and every other table, picture and animation it wrote |
| `model` | the solved model if it was kept; `partial.mph` of a failed or stopped run |
| `logs` | the logs of COMSOL and of the runner, and the use of processor and memory |
| `other` | everything else, such as compiled classes and recovery files |

The runner deletes nothing by itself, except the solved model of a job when nobody asked for it.

### files

| Command | Prints |
|---|---|
| `comsolq files` | every folder with the size of each kind, newest first, and the free disk |
| `comsolq files J142` | the path of the folder and every file in it, and whether its results were fetched |
| `--mine`, `--project NAME`, `--older 30d`, `--sort model` | limit or sort it |

```text
$ comsolq files --project fan-noise
folder                                original  results    model     logs    other      all
J142  Blade modes, gap sweep, 24 runs     3 MB    17 MB        -     4 MB     1 MB    25 MB
J141  Fan cover, dense sweep             12 MB     8 MB   610 MB   620 KB    31 KB   631 MB
J140  Fan cover, coarse sweep            12 MB     8 MB        -   245 KB    31 KB    20 MB
3 folders                                27 MB    33 MB   610 MB     5 MB     1 MB   676 MB
1,244 GB free on Windows
next: comsolq clean J141 model --dry-run
```

### fetch

```text
comsolq fetch J147 [J151 ...] [KIND ...] --to results/tip
```

Copies the results into your project. Other kinds only when you name them:
`comsolq fetch J147 results model --to DIR`.

- A batch gets one folder per run, `J147.1` to `J147.3`, and a table `runs.csv` with number, script,
  state, time and parameters of every run. Only the runs that are done are copied. The answer names the others.
- A failed or stopped run is copied only when you name it, and the answer says that it is unfinished. What was
  solved is its model: `comsolq fetch J147.2 model --to DIR` brings [`partial.mph`](problems.md#failures).
- If a file with other contents is already there, nothing is copied and the answer names it (exit code 2),
  unless you add `--replace`. `runs.csv` is the runner's own table: each `fetch` adds its runs or renews
  their lines.
- The runner notes what was fetched. Only fetched results may be [cleaned](#clean) without asking.

### clean

```text
comsolq clean JOB ... KIND ... [--unfetched]
comsolq clean --older 30d KIND ... [--unfetched]
```

Deletes these kinds of files from the folders of these jobs. `comsolq undo` brings them back for 10 minutes,
then they are gone. Look with `--dry-run` first.

```text
$ comsolq clean J139 J141 model other
deleted 6 files, 790 MB, of 2 jobs
undo: comsolq undo 815, until 17:38
```

- `--older 30d` means every job of your project that ended before. Another project needs `--any`.
- `all` stands for all five kinds.
- Jobs that wait or run are left out, and the answer names them.
- Results that were never fetched stay. `--unfetched` deletes them too: then nobody has them any more.
- The job itself stays in the list, with its parameters, times and peak memory. `comsolq again` still
  works. If its original files were deleted, it takes them from the project, provided they have not
  changed there.

## Page Settings

Settings belong to the owner. Agents only read them, unless the owner asks for a change. The one exception is
`comsolq engine start` after [exit code 5](problems.md#the-runner-itself).

### machine

| Command | Effect |
|---|---|
| `comsolq machine` | every computer: address, what it has, its limits, what COMSOL and other programs use now, what runs there, and why it takes no jobs if it takes none |
| `comsolq machine win --cores 20 --memory 52` | how much of its cores and memory COMSOL may use. `max` stands for all: `--cores max` |
| `comsolq machine win --gpu off`, `--gpu on` | whether COMSOL may use the GPU |
| `comsolq machine win --keep-free 50` | GB of disk that stay free. Below that nothing new starts there. |
| `comsolq machine mac --pause`, `--resume` | no new jobs there; running ones finish |
| `comsolq machine add "Lab PC" --ssh lab` | Adds a computer. First `ssh lab` has to work without a password on the computer with the queue. The runner then copies its program to the new one and looks for COMSOL there. It takes jobs at once, at first with all its cores and four fifths of its memory. `--cores 28 --memory 100` can stand here as well. |
| `comsolq machine mac --ssh ADDRESS` | changes its address. In the same way `--name`, `--comsol FOLDER` for where COMSOL is, `--folder FOLDER` for where its jobs run. |
| `comsolq machine check mac` | whether it answers, and which COMSOL is there |
| `comsolq machine remove "Lab PC"` | Takes it out of the settings. Refused while jobs run there. |

### engine

| Command | Effect |
|---|---|
| `comsolq engine` | state and version, the connection to every other computer, and who stopped it |
| `comsolq engine log` | the last lines of the engine's own log |
| `comsolq engine start`, `stop`, `restart` | COMSOL runs go on when the engine stops. It stays off until `start`. |
| `comsolq engine install`, `uninstall` | copies the programs into place and starts the engine at every login |

`comsolq help` prints this page, `comsolq help submit` one part of it, `comsolq help agent` the
[guide](README.md).

## The pages as commands

| On the page Queue | Command |
|---|---|
| Counts, schedule and list | `comsolq list`, `comsolq list --ended` |
| Search field, a project, "failed" | the same with `--search blade`, `--project fan-noise`, `--state failed` |
| Open a job | `comsolq show J141 --log` |
| Drag a row or a block to another place, arrow keys on the queue number | `comsolq move J146 --before J145` or `--after J145` |
| Drag a block to another computer | the same with `--machine mac` |
| Drag the lower edge of a block | `comsolq set J146 --cores 8` |
| What would happen, while dragging | the same command with `--dry-run` |
| Change computer, cores, priority, memory or GPU | `comsolq set J146 --priority high` |
| "Keep the solved model" | `comsolq set J146 --keep-model` |
| "Start next" | `comsolq move J146 --first` |
| "Pause", "Resume" | `comsolq pause J146`, `comsolq resume J146` |
| "Stop, keep the solved steps", "Stop, keep nothing", "Remove" | `comsolq stop J141`, `comsolq stop J141 --kill` |
| The line for the agent there | `comsolq stop J141 --note "The gap must be 0.4 mm"` |
| "Run again" | `comsolq again J139` |
| Several ticked jobs | the same commands with several numbers |
| "Undo" | `comsolq undo 812` |
| "Pause queue", "Resume queue" | `comsolq pause`, `comsolq resume` |

| On the page Files | Command |
|---|---|
| The table, a click on the head of a column | `comsolq files`, `comsolq files --sort model` |
| Open a job | `comsolq files J142` |
| Tick jobs and choose kinds | `comsolq clean J139 J141 model other --dry-run` |
| "Delete" | the same without `--dry-run` |

| On the page Settings | Command |
|---|---|
| The cards | `comsolq machine` |
| Drag the white line | `comsolq machine win --cores 20`, `comsolq machine win --memory 52` |
| GPU, "keep ... GB free" | `comsolq machine win --gpu off`, `comsolq machine win --keep-free 50` |
| "Takes new jobs" | `comsolq machine mac --pause`, `comsolq machine mac --resume` |
| SSH address, COMSOL folder, job folder | `comsolq machine mac --ssh ADDRESS --comsol FOLDER --folder FOLDER` |
| "Check" | `comsolq machine check mac` |
| "Add a computer" | `comsolq machine add "Lab PC" --ssh lab` |
| "Remove" | `comsolq machine remove "Lab PC"` |
| "Start it", when the engine does not answer | `comsolq engine start` |
