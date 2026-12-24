# Commands

Run `comsolq help` for the installed command list, `comsolq help submit` for one command
or `comsolq help agent` for the [guide](README.md). Run `comsolq --version` for the CLI version.
Examples use sample times and job numbers. See [testing](../testing.md) for the difference
between local solves and helper replay.

| Page | Commands |
|---|---|
| [Queue](#page-queue) | hand in: [submit](#submit), [measure](#measure) |
| | follow: [wait](#wait), [inbox](#inbox), [list](#list), [timeline](#timeline), [show](#show) |
| | change: [set](#set), [move](#move), [pause and resume](#pause-and-resume), [stop](#stop), [again](#again), [undo](#undo) |
| [Files](#page-files) | [files](#files), [fetch](#fetch), [clean](#clean) |
| [Settings](#page-settings), for the owner | [machine](#machine), [engine](#engine) |

## Rules for all commands

| | |
|---|---|
| **Which job** | `J141` is a job. `J142` can name a batch and `J142.4` its fourth run. Many commands take several IDs, e.g. `comsolq stop J141 J142.4`. |
| **Yours** | The nearest folder with `AGENTS.md` above or at the current folder, otherwise the Git root or the current folder. `--mine` matches this root on this computer across sessions. Changing another project's jobs needs `--any` and the owner's permission. |
| **Which computer** | Ask before using COMSOL on another computer. `--machine auto` (Any computer) includes every eligible connected computer. To use just one, give its name from `comsolq machine`. |
| **`--dry-run`** | Preview a change before applying it. A helper can still send inputs and run COMSOL checks on the queue computer. |
| **`--json`** | Return the answer in fields. |
| **`--as "Codex"`** | Sets the displayed name. Session identity still comes from the calling program's environment. |
| **Answers** | A session can receive unread [messages](#inbox) before the result. Keep the change number for [undo](#undo) when offered. |
| **Questions** | No command ever asks back or waits for a key. |

### Exit codes

| Code | Meaning | What to do |
|---|---|---|
| 0 | It worked. After `wait` and `fetch`: all jobs are done. | go on |
| 1 | After `wait`: all jobs have ended, at least one failed. After `fetch`: at least one failed. | `comsolq show ID --log` with a number from the answer |
| 2 | The command was refused. Check the message before retrying, especially after setup. | read the message, it names the reason |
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
| `--priority high` | From first to last, [`cutoff`, `high`, `medium` (default), `low`](#priorities). |
| `--cores 8`, `--memory 24`, `--machine win`, `--gpu off` | Fixes a choice. Default: the runner decides, also written `auto`. Memory is in GB; the runner [finds out](memory.md) what a model needs, and books more than you fixed only if the solver asks for it. `--gpu on` means only with the GPU. |
| `--tell first` | When you are told: `end`, once when all have ended; `first`, also after the first run; `each`, after every run. Default: `end`. |
| `--study std2` | Which study of a model file to solve. Needed only when it has several. |
| `--keep-model` | Keeps the solved model, up to 1 GB, as `TipSweep-result_store.mph`. Without it the model is deleted when the job is done. Use it only when the owner wants the file. |
| `--again` | Runs it even if exactly the same work is already done. |

The runner [checks and compiles scripts](script.md#what-submit-checks) and inspects model files.
Use the number returned by submit in [wait](#wait). See [Being told](README.md#being-told)
for optional notices.

```text
comsolq submit TipSweep.java "hmax=2[mm]" --each "length=40[mm],50[mm],60[mm]"
comsolq wait J147
```

- The script or model and its input files are copied at this moment. Changing them later does not
  change the job.
- Work that is already waiting, running or done is not done twice. The answer names the job that has it,
  and a new batch holds only the runs that do not exist yet. `comsolq fetch J142 J151 --to DIR` brings
  both together. Same work means the same contents of script and
  input files and the same parameters. It runs again if results of the existing job were
  [deleted](#clean), or if you want the solved model and it was not kept.
- More cores or GB than COMSOL may use on that computer are refused. `comsolq machine` shows the limits.

### measure

```text
comsolq measure SCRIPT.java [name=value ...]
comsolq measure --unknowns 500000 --kind sweep
```

Use `comsolq measure MODEL.mph [name=value ...] [--study std1]` for a saved model.
A file measurement can reuse matching history. A fresh one needs two free CPU cores and 4 GB
for up to ten minutes. COMSOL can start solving before the first size reading reaches the log.
Use `--unknowns` with `--kind sweep`, `load` or `eigen` for a [table estimate](memory.md#ask-the-runner)
without starting COMSOL.

### wait

```text
comsolq wait [J147 ...] [--for 25m]
```

Prints nothing until there is something to tell, then says it and returns. Without a job it covers active work and unread
messages from this session in the current project.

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

- Other runs can continue after a failure. Repeated failures can pause a batch.
- Call it again as often as you like. With a job number it repeats the end and an open question. A
  warning and the first result come only once, then it goes on waiting. Without a number it tells only
  what you have not heard yet.
- While jobs wait for the owner or for a computer that is offline, it goes on waiting.
- `comsolq wait J142.1` waits for one run of a batch. Any session may wait for any job.

Once ordinary `wait` has received a pending status, it reconnects after a temporary loss of
the engine. A positive `--for` covers the whole wait, including reconnects. At the deadline
you get the last pending status (4), which may be stale, or 5 if no status arrived.
An initial connection failure can return 5 immediately. `--for 0s` asks once. Neither
`show --follow` nor `wait --wake` retries this way. If a change loses its reply, check
the queue before trying it again.

Use `comsolq wait --wake` alone for a [Claude Code hook](../../research/notes/agent-messages.md#claude-code).
With `CLAUDE_CODE_SESSION_ID` it waits for news, prints a short notice to standard error and
exits with code 2. It exits silently with 0 when there is nothing to deliver or another wait
covers the work. Read the message with `comsolq inbox`. Use ordinary `wait` in other clients.

### inbox

```text
comsolq inbox [--all]
```

Read unread messages for this session and project on this computer. A helper session has
its own inbox even if the session ID matches one on the queue computer. Without a session
ID you share the untagged inbox for this project. `--all` includes messages read in the last
seven days. A command with a session ID can also print unread messages before its result
(`messages` in JSON). This excludes previews, help, engine commands, timeline, wait and inbox. An active
wait reserves its own messages.

After 30 minutes without activity from a Codex or Claude Code session, another such session in
the same project directory can pick up its unread messages once they are also 30 minutes old.
This is an inactivity estimate. The runner cannot tell whether the session closed.

### Priorities

Within each priority, jobs are tried in submission order unless moved. A job that cannot start
now keeps its place. The runner tries the next job, even at a lower priority. A paused job waits.

**Cutoff can cost other jobs their progress.** The runner first looks for free resources on all
eligible computers. If necessary, it stops only the lower-priority runs needed to make room on one
computer, lowest priority first and newest submission first within a priority. If that cannot free
enough, it stops none. It waits for the stops to finish before using those resources.

After the Cutoff ends, interrupted jobs compete again in their original order and priority.
They restart from scratch under the same job numbers. Keep waiting on those numbers. Each stopped
attempt stays in [history](#timeline). A job you stop yourself stays stopped.

### list

| Command | Prints |
|---|---|
| `comsolq list`, or only `comsolq` | what runs and what waits, in queue order, with parameters and progress |
| `comsolq list --ended --last 1d` | jobs that ended or were removed, newest first |
| `--mine`, `--project NAME`, `--state failed`, `--search TEXT` | limit the list. A batch is shown when one of its runs fits, also while others go on. |

```text
$ comsolq
2 running, 12 waiting, 4 done, 1 failed
     J141  Fan cover, dense sweep    mesh=coarse ribs=on,off    Windows, 16 cores, GPU   60 %
     J143  Clip stiffness, 12 runs   gap 3 values, width 4      Windows                  1 done
  1  J145  Mount transmissibility    version=v2                                          Waiting
  2  J146  Fan cover, full mesh      mesh=full ribs=on                                   Waiting
```

### timeline

```text
comsolq timeline
comsolq timeline --json > runs.json
comsolq timeline --slots --json
comsolq timeline --slots --json --span 5 --earlier
comsolq timeline --slots --json --zoom 2 --at 0.25
comsolq timeline --slots --json --focus 0.5 --zoom -1
comsolq timeline import runs.json --source "Other queue"
```

History covers every ended job, including replaced jobs. Cleaning files leaves history intact.
The text groups runs by computer and source. JSON gives `total` and all `runs`, newest first.
`startMs` and `endMs` are milliseconds since 1970 in UTC. A run that never started has no
start time or cores. `replay` distinguishes test runs from COMSOL. `priority` is present when known.
Local jobs have an empty source. An interrupted run uses `Attempt N` with the same job number.
`machineCores` and `system` give the computer's physical core count and operating system when known.

`--slots --json` gives the Queue view with `counts`, `schedule` and `spans`. The waiting `rows` include
paused jobs, priority and target. The `finished` rows show recorded priority and the computer used.
One time axis covers all computers. A slot represents one booked core. Only started runs appear,
from their recorded start to their end or to the current time while running or stopping. The default
fits the full history. Use `--span` with a value in minutes from `spans` (0 fits all).

Time positions range from 0 on the left to 1 on the right. Each `--focus 0.5` centres the view
on the midpoint and cuts the visible duration to a quarter. Replace 0.5 with any position.
Use `--zoom 2` to zoom in two steps or `--zoom -1` to zoom out one step. Zoom applies after
any focus. Each step halves or doubles the duration down to 10 ms or up to the wider of the
full history and the chosen span.
Use `--at 0.25` to keep the time a quarter of the way across in place where possible. Without
`--at`, zoom follows the latest run or uses the centre after a focus. The schedule gives this
position in `zoomAt` and the available directions in `canZoomIn` and `canZoomOut`.
Use `--earlier` or `--later` to pan after zooming.

Only the owner on the queue computer can import a complete UTF-8 export. Choose one distinct,
case-sensitive label per source queue (1 to 64 characters). Keep using the same label for later
exports. Labels ending in ` · Attempt N` and `Attempt N` itself are reserved. Only the source queue's
own jobs and interrupted attempts are copied. A repeat adds no duplicates and can fill in missing
computer details or priority from an older export. Any conflict for the same source and job ID
refuses the whole import. Imported core counts must be between 1 and 4096. Imports only add history.
They do not add jobs or computers, copy files or change what can run.

### show

| Command | Prints |
|---|---|
| `comsolq show J141` | state, percent, step, parameters, computer and why, memory, [checks](problems.md#warnings-while-a-job-runs), files, and what others did to it |
| `comsolq show J141 --log` | also the last 40 lines of COMSOL's log and of the script's output; `--lines 200` for more |
| `comsolq show J141 --follow` | one line per change of stage and per 10 %, until the job ends |
| `comsolq show J142` | a batch with one line per run: number, script, parameters, state. With `--log` also the last lines of each failed run. |

```text
$ comsolq show J141
J141 running, 60 %, frequency 60 of 98
Fan cover, dense sweep, project fan-noise, Claude Code, priority medium
FanCover.java mesh=coarse ribs=on,off
Windows, 16 cores and the GPU. GPU selected for this run.
memory 3.9 GB in use, 7 GB booked, from 7 earlier runs
checks: activity ok, convergence ok, GPU ok, memory ok, speed ok
results: 0 of 3 ready, folder D:\comsol-jobs\J141
next: comsolq wait J141
```

```text
$ comsolq show J150
J150 running, 2 of 4 done, 1 failed
layout_01.mph and 3 more, project layer-stack, Codex, priority medium
J150.1  layout_01.mph  done, 4 min, 3 files
J150.2  layout_02.mph  failed: "The solver did not converge at load step 18 of 24."
J150.3  layout_03.mph  done, 5 min, 3 files
J150.4  layout_04.mph  running, 40 %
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
undo: comsolq undo 812
```

### move

| Command | Effect |
|---|---|
| `comsolq move J146 --before J145` | Changes the place in the queue. Also `--after J145` and `--last`, and together with `--machine`. Priority changes only as needed to fit between the new neighbours. |
| `comsolq move J146 --first` | To the front, also past other projects. Moving ahead of a Cutoff requires explicitly choosing Cutoff first. |

Going past jobs of others, or up to `high` or `cutoff`, is for what the owner is [waiting for](README.md#rules).

### pause and resume

`comsolq pause J146` holds back a waiting job of yours, others pass it. `comsolq resume J146` lets it go on,
also when the runner itself has paused it. Without a job both mean the whole queue, which is for the owner.

### stop

| Command | Effect |
|---|---|
| `comsolq stop J141` | Removes a waiting job. Stops a running one and keeps what is solved. |
| `comsolq stop J141 --waiting-only` | Removes jobs only if all selected runs are still waiting. If one has started or been replaced, nothing changes. |
| `comsolq stop J141 --kill` | Ends it at once and keeps nothing. |
| `comsolq stop J141 --note "The gap must be 0.4 mm"` | Tells the agent that handed it in why. |
| `comsolq stop --mine` | Stops all waiting and running jobs of your project, also those of other agents. |

Use current IDs. An explicit stop, including `--kill`, refuses an old run number or a batch
containing a replaced run. Check `show` before choosing which current runs to stop.

### again

```text
comsolq again J139 [--cores 4] [--memory 24] [--machine mac] [--gpu off] [--priority high] [--keep-model]
```

Queues the same script and parameters once more, with other settings if given. It solves from the beginning.
A running job is stopped first. Check for a partial model before relying on saved steps. This is also the only way to change the cores or
the computer of a running job.

Keep the new number from the answer. Suppose `again J142.4` creates `J151`.

| Command | Which run or folder |
|---|---|
| `wait J142`, `fetch J142 --to DIR` | The whole batch with J151 in place of run 4. |
| `wait J142.4`, `fetch J142.4 --to DIR` | J151. Edits with `set`, `move`, `pause` and `resume` also follow replacements. |
| `stop J142.4`, `again J142.4` | Refused. Use J151 explicitly. |
| `clean J142 model --dry-run` | Only the original J142 folder. J151 has its own folder. |

Each rerun keeps its original project, even with `--any`. Run jobs from different projects separately.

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

Ask for `--keep-model` if you need a solved model. Use `files` to see what remains after a run.

### files

| Command | Prints |
|---|---|
| `comsolq files` | every folder with the size of each kind, newest first, and the free disk |
| `comsolq files J142` | the path of the folder and every file in it, and whether its results were fetched |
| `--mine`, `--project NAME`, `--search TEXT`, `--older 30d`, `--sort model` | limit or sort it |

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

Choose a destination in your project outside the runner and job folders. By default
only results are copied. Name other kinds explicitly, as in
`comsolq fetch J147 results model --to DIR`.

- A batch gets one folder per run, `J147.1` to `J147.3`, and a table `runs.csv` with number, script,
  state, time and parameters of every run. Only the runs that are done are copied. The answer names the others.
- A failed or stopped run is copied only when you name it, and the answer says that it is unfinished. What was
  solved is its model: `comsolq fetch J147.2 model --to DIR` brings [`partial.mph`](problems.md#failures).
- If a file with other contents is already there, nothing is copied and the answer names it (exit code 2),
  unless you add `--replace`. `runs.csv` is the runner's own table: each `fetch` adds its runs or renews
  their lines.
- On a helper, files go to the receiving computer. The queue marks results fetched only after
  the receiver confirms the checked copies. Only fetched results may be [cleaned](#clean) without asking.

### clean

```text
comsolq clean JOB ... KIND ... [--unfetched] [--preview TOKEN]
comsolq clean --older 30d KIND ... [--unfetched] [--preview TOKEN]
```

Deletes these kinds of files from the folders of these jobs. `comsolq undo` brings them back for 10 minutes,
then they are gone. Look with `--dry-run` first. The selection follows the physical folders
shown by `files`. Cleaning the old folder after `again` leaves the replacement folder alone.
To delete only the files you checked, replace `--dry-run` with `--preview TOKEN`. Use the token
from the preview (`data.preview` in JSON). If the selection or files changed, nothing is deleted.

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
  needs the original inputs. If cleaned, retry from the original computer and project with
  unchanged inputs. A helper also needs its saved receipt for each input.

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
| `comsolq machine add "Lab PC" --ssh lab` | Connects a helper over SSH. A first add by the owner can install a supplied Mac package. |
| `comsolq machine mac --ssh ADDRESS` | changes its address. In the same way `--name`, `--comsol FOLDER` for where COMSOL is, `--folder FOLDER` for where its jobs run. |
| `comsolq machine check mac` | whether it answers, and which COMSOL is there |
| `comsolq machine remove "Lab PC"` | Takes it out of the settings. Refused while jobs run there. |

**Add a helper from the queue computer**

Use a trusted SSH alias such as `lab` with a verified host key and non-interactive login.
The queue computer opens the connection and runs `.comsol-runner/bin/comsolq bridge` on the
helper. Use matching runner versions. Set installation and storage paths from the queue
computer. A helper must use the folders it reports.

For an existing running helper skip to step 3. For automatic setup on a new Mac, sign in
on the Mac first. It needs Xcode Command Line Tools, a private home without `.comsol-runner`
or `comsol-jobs`, and no `COMSOLQ_*` environment settings.

1. On a trusted Mac of the same architecture, from the repository root, build the same
   version as the queue. Choose an unused output name matching the SSH alias.

   ```sh
   cargo build --release -p comsolq && zsh frontend/mac/build.sh release && python3 tools/package_helper.py lab.cqh
   ```

2. Put both `lab.cqh` and `lab.cqh.sha256` in the queue owner's `~/.comsol-runner/helpers/`.
   Use trusted files under the owner's control. The checksum checks for damage only.
3. In the owner's own terminal on the queue computer, using the default runner folder, run

   ```text
   comsolq machine add "Lab PC" --ssh lab --dry-run
   comsolq machine add "Lab PC" --ssh lab
   comsolq machine
   ```

The preview makes no connection. Only the actual first add by the local owner can use the
package if the helper does not answer. This runs the Mac login installer. A check, startup
or address change cannot install it. Wait for the computer to appear online before using it.
If setup loses its reply, inspect the Mac runner folder and login service before retrying.
`machine remove` removes registration only. Live SSH and login setup still need verification.

### engine

```text
comsolq engine [status]                 Version, computers and last log entry. Exit 5 when offline.
comsolq engine log [--lines 40]         Read recent lines, even when the engine has stopped.
comsolq engine start                    Start and enable login again if installed.
comsolq engine stop                     Disable login and stop the engine. Running solves go on.
comsolq engine restart                  Stop and start again.
comsolq engine install [--window PATH]  Install or update for this user and start at login.
comsolq engine install --helper [--window PATH]  Install a first Mac helper locally.
comsolq engine uninstall                Stop, remove login and programs, keep queue and files.
```

Engine commands act on the computer where you type them. A helper needs a connection to the
queue for status. Its local log is available offline. For a manual Mac helper installation,
use `engine install --helper` before either `~/.comsol-runner` or `~/comsol-jobs` exists.
For a foreground helper,
start `comsolq-engine --helper` directly. On Windows this requires manual placement of the
matching CLI and engine in `~/.comsol-runner/bin` and an SSH shell able to run the bridge
command. Automatic helper installation is Mac only.

Use --dry-run first to see what would change. A custom COMSOLQ_HOME allows local starts and stops
but cannot change login settings. Without an installation the engine starts from the build folder.

Close the window before updating. Run install from the new build, with comsolq-engine beside comsolq.
On Windows put comsol-runner.exe beside it or use --window to name it. On the Mac use --window
"frontend/mac/.generated/COMSOL runner.app" from the project root. The installer copies the programs
to ~/.comsol-runner/bin. On Windows it adds a scheduled task, a Start menu shortcut and a user PATH
entry. On the Mac it adds a LaunchAgent, a link in ~/Applications and a PATH line in ~/.zprofile.
Sign in again for the new PATH.

The engine saves up to seven daily copies in backup/ inside its folder. It keeps separate copies before
database upgrades. These contain the queue and history. Save the job folders separately.

To recover, stop the engine and confirm it is offline. Wait for any running solves and check the job
folders against the copy to avoid starting completed work twice. Move runner.db, runner.db-wal and
runner.db-shm together to an empty recovery folder if present. Copy the chosen backup to runner.db,
leaving the backup intact. Run comsolq engine start and check comsolq list and comsolq engine log.

The login and uninstall procedures still need live verification. The [restart check](../testing.md)
covers a controlled engine restart on Windows.

## The pages as commands

This maps the [interactive draft](../../design/index.html) to commands.

| On the page Queue | Command |
|---|---|
| Counts and list | `comsolq list`, `comsolq list --ended` |
| Shared time axis, slots and ended runs | `comsolq timeline --slots --json`, [zoom and pan](#timeline) |
| Search field, a project, "failed" | `comsolq list` with `--search blade`, `--project fan-noise`, `--state failed` |
| Open a job | `comsolq show J141 --log` |
| Drag a waiting row or use arrow keys on the queue number | `comsolq move J146 --before J145` or `--after J145` |
| What would happen, while dragging | the same command with `--dry-run` |
| Change computer, cores, priority, memory or GPU | `comsolq set J146 --priority high` |
| "Keep the solved model" | `comsolq set J146 --keep-model` |
| "Start next" | `comsolq move J146 --first` |
| "Pause", "Resume" | `comsolq pause J146`, `comsolq resume J146` |
| "Stop, keep the solved steps", "Stop, keep nothing" | `comsolq stop J141`, `comsolq stop J141 --kill` |
| "Remove" | `comsolq stop J141 --waiting-only` |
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
| "Delete" | replace `--dry-run` with `--preview TOKEN` |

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
