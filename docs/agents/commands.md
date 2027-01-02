# Commands

Run `comsolq help` for the installed command list, `comsolq help submit` for one command
or `comsolq help agent` for the [guide](README.md). Run `comsolq --version` for the CLI version.
Examples use sample times and job numbers. See [testing](../testing.md) for the difference
between local solves and helper replay.
For another app, see the [JSON reference and working examples](cli-api.md), including
[how to resume a subscription](cli-api.md#reconnect-and-replay).

| Page | Commands |
|---|---|
| [Queen](#page-queen) | [submit](#submit), [measure](#measure), [wait](#wait), [inbox](#inbox), [list](#list), [progress](#progress), [watch](#watch), [timeline](#timeline), [move](#move), [pause and resume](#pause-and-resume) |
| [Jobs](#page-jobs) | [list](#list), [show](#show), [set](#set), [pause and resume](#pause-and-resume), [stop](#stop), [again](#again), [undo](#undo) |
| [Projects](#page-projects) | [project](#project), [projects](#projects), [progress](#progress) |
| [Files](#page-files) | [files](#files), [fetch](#fetch), [clean](#clean) |
| [Settings](#page-settings) | [python](#python), [recording](#recording), [machine](#machine), [engine](#engine) |

## Rules for all commands

| | |
|---|---|
| **Which job** | `J141` is a job. `J142` can name a batch and `J142.4` its fourth run. Many commands take several IDs, e.g. `comsolq stop J141 J142.4`. |
| **Yours** | The nearest folder with `AGENTS.md` or `comsolq.toml` above or at the current folder, otherwise the Git root or the current folder. `--mine` matches this root on this computer across sessions. Changing another project's jobs needs `--any` and the owner's permission. |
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

## Page Queen

### submit

```text
comsolq submit SCRIPT.java [name=value ...] [options]
comsolq submit MODEL.mph   [name=value ...] [--study std1] [options]
comsolq submit SCRIPT.py   [name=value ...] [--python NAME] [--requires numpy,scipy] [--input FILE] [--output PATTERN] [options]
comsolq submit A.java B.java plate.mph [name=value ...] [options]
```

Several files, or several values with `--each`, are one batch: one number, one folder, and
[one message](README.md#being-told) after its last run. The runs are numbered in the order you name them,
file by file. Parameters and options count for every file, and a parameter that one of them does not
have is refused for COMSOL. Submit [Python](python.md) and COMSOL files separately.
`comsolq show J142` says which run is which.

| Option | Meaning |
|---|---|
| `name=value` | A parameter of the script or model. Put it in quotes when it has brackets: `"length=60[mm]"`. The Mac's shell refuses it otherwise. |
| `--each "gap=0.4[mm],0.5[mm]"` | One run per value, numbered in this order. With several `--each`, every combination; the last one changes fastest. |
| `--runs plan.csv` | One run per line of a table. The first line holds the parameter names. |
| `--request-id KEY` | Save a submission key in this project. If the reply is lost, repeat the same request with the same key to read the original answer. A changed request needs a new key. [Details](cli-api.md#submit-and-again). |
| `--python science` | Use the named Python environment. Default is `default`. See `comsolq help python`. |
| `--requires numpy,scipy` | Require installed Python distributions by name. No version or installation commands. |
| `--input math_tools.py` | Include a file beside the Python script. Repeat for modules and data. |
| `--output "result*.json"` | Require matching Python results in the working folder. Repeat for more patterns. Declare at least one here or with `#RUN out`. |
| `--round 8`, `--new-round`, `--experiment FN8.2.1` | Choose one to [number experiments](#project). Without one of these options the submission keeps only its J numbers. |
| `--project-code FN` | Select a registered project for a round. Can come from `comsolq.toml`. |
| `--task 2`, `--set 1` | Choose positive numbers in the round. A full experiment ID already includes both. |
| `--task-key blade`, `--set-key fine` | Reuse a number for a stable name, or allocate one for a new name. |
| `--machines win,mac` | One run on each named computer in a numbered submission. Use this instead of `--machine` only with approval for all targets. |
| `--project "test Sonic"` | Project name shown for this batch. Defaults to the project folder name. Use one line without a path. |
| `--name "Tip sweep"` | A name to recognise it by. Default: script and parameters, or the first of several files and how many more. |
| `--priority high` | From first to last, [`cutoff`, `high`, `medium` (default), `low`](#priorities). |
| `--retries 2` | Allow two retries after the first attempt. The queue default is one. Zero disables failure retries. See [retries](#retries). |
| `--cores 8`, `--memory 24`, `--machine win`, `--gpu off` | Fixes a choice. Default: the runner decides, also written `auto`. Memory is in GB; the runner [finds out](memory.md) what a model needs, and books more than you fixed for measured RAM overruns or a script minimum. `--gpu on` means only with the GPU. |
| `--tell first` | When you are told: `end`, once when all have ended; `first`, also after the first run; `each`, after every run. Default: `end`. |
| `--study std2` | Which study of a model file to solve. Needed only when it has several. |
| `--keep-model` | Keeps the solved model, up to 1 GB, as `TipSweep-result_store.mph`. Without it the model is deleted when the job is done. Use it only when the owner wants the file. |
| `--again` | Runs it even if exactly the same work is already done. |

The runner [checks and compiles Java scripts](script.md#what-submit-checks) and inspects model files.
For Python it checks the declarations and inputs. The script runs only when dispatched.
The local engine or helper copies the script or model, declared inputs and any runs CSV before
queueing the check. Keep these files unchanged until the command replies. Two workers can check
or transfer files at once, with room for 128 waiting requests. If the queue is full, retry later.
Checks can finish out of order. Once a check passes, the job appears in both windows and in `list`.
The [priority rules](#priorities) then decide which jobs run first.
Use the number returned by submit in [wait](#wait). See [Being told](README.md#being-told)
for optional notices.

```text
comsolq submit TipSweep.java "hmax=2[mm]" --each "length=40[mm],50[mm],60[mm]" --project "test Sonic"
comsolq wait J147
```

- Use the same name on each submission to group jobs in Queen, `list` and `files`. For example,
  `comsolq list --project "test Sonic"` finds that name across folders. Ownership and `--mine`
  still use the original folder on the submitting computer. For jobs without experiment numbers, duplicate checks use both that folder
  and the project name. Identical inputs in two named projects run separately.
- The script or model and its input files are copied at this moment. Changing them later does not
  change the job.
- Work that is already waiting, running or done is not done twice. The answer names the job that has it,
  and a new batch holds only the runs that do not exist yet. `comsolq fetch J142 J151 --to DIR` brings
  both together. Same work means the same contents of script and
  input files and the same parameters. Python also compares the environment name, required
  packages and file declarations. It runs again if results of the existing job were
  [deleted](#clean), or if you want the solved model and it was not kept.
- More cores or GB than COMSOL may use on that computer are refused. `comsolq machine` shows the limits.
- For numbered jobs, the same experiment can run on different targets. Repeating a target
  finds the existing work. An Auto request first looks for matching Auto work, then for
  matching work on a named computer. A pinned request can also find an Auto job already
  assigned to that computer. To repeat a specific run, use `again` with its J number.
  See [project](#project) for pairing, sweep keys and input conflicts.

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
(`messages` in JSON). This excludes previews, help, engine commands, progress, watch, timeline, wait and inbox. An active
wait reserves its own messages.

After 30 minutes without activity from a Codex or Claude Code session, another such session in
the same project directory can pick up its unread messages once they are also 30 minutes old.
This is an inactivity estimate. The runner cannot tell whether the session closed.

### Priorities

The runner tries Cutoff, High, Medium, then Low. Within each priority it uses submission order
unless jobs have moved. A job that cannot start now keeps its place. The runner tries later jobs
of the same priority before looking at lower priorities. It skips paused jobs.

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
| `comsolq list --project-code FN --round 8 --task 2 --set 1` | narrow a project by round, task and parameter set. Stop at any level. |
| `comsolq list --ended --experiment FN8.2.1-W` | find ended runs by experiment and actual computer. Leave off `-W` to compare computers. |
| `--mine`, `--project NAME`, `--state failed`, `--search TEXT` | limit the list. A batch is shown when one of its runs fits, also while others go on. |

```text
$ comsolq
2 running, 12 waiting, 4 done, 1 failed
     J141  Fan cover, dense sweep    mesh=coarse ribs=on,off    Windows, 16 cores, GPU   60 %
     J143  Clip stiffness, 12 runs   gap 3 values, width 4      Windows                  1 done
  1  J145  Mount transmissibility    version=v2                                          Waiting
  2  J146  Fan cover, full mesh      mesh=full ribs=on                                   Waiting
```

### progress

```text
comsolq progress [--project NAME|--all-projects|--batch JOB] [--eta] [--json]
comsolq progress --batch J142 --eta --json
comsolq progress --all-projects --eta --json
comsolq progress --project fan-noise --eta --json
comsolq progress --eta --json
```

Read overall progress once. Choose one scope or omit it for the whole queue.
An unknown project or batch exits with code 2. Neither `progress` nor `watch` reads inbox messages.

- `--project NAME` matches the displayed name exactly across folders.
- `--all-projects` returns a JSON array sorted by project name. All entries use the same
  queue snapshot and clock. Projects with only saved history are included. An empty list is `[]`.
- `--batch J142` returns one object with `batch` and `project`. Use the submission number,
  including for a single run. Like `show`, it follows replacements and counts only the latest
  run of each member. Old batches are available after they leave the live list.

```json
{"now":1790000000,"project":"fan-noise","queuePaused":false,"percent":37.5,"total":4,"remaining":2,"running":1,"stopping":0,"offline":0,"waiting":1,"paused":0,"done":1,"failed":1,"stopped":0}
```

Each run in a batch has equal weight. Queue and project totals include the full saved history,
including previous runs and imports, even when older jobs have left the live list.

- `percent` is the sum of 100 for each success and the latest percentage of each active run,
  divided by `total` and rounded down to two decimal places. Waiting, paused, failed and stopped
  runs contribute zero. In the example the running job is at 50%. New runs and failures can lower
  the average. An empty queue has `percent: null`.
- `remaining` adds the five separate counts `running`, `stopping`, `offline`, `waiting` and `paused`.
  An offline run uses its last reported progress. `queuePaused` applies to the whole queue.
  When `remaining` is zero, check `failed` and `stopped` before treating the result as successful.
- `now` is the engine time in seconds since the Unix epoch. `project` is null for the whole queue.

Add `--eta` to any scope for three extra fields. The expected finish is the last projected end
among the remaining runs. Concurrent runs can finish together.

| `etaStatus` | `remainingSeconds` | `estimatedFinishAt` |
|---|---|---|
| `estimated` | Seconds left, rounded up | Unix seconds, on the same clock as `now` |
| `provisional` | Rough seconds left | Unix seconds, with at least one default duration in the forecast |
| `unavailable` | null | null, at least one run has no reliable placement or end |
| `finished` | 0 | null, no future finish |
| `empty` | null | null, no runs |

The estimate uses active end times and projects queued runs in priority order across all projects.
It uses current computer limits, reservations and expected durations. Without timing history, a
queued run can use the average projected duration of active members of its batch that have made
progress on the same file, computer, core count and GPU setting. The scheduler otherwise starts
with a rough ten-minute duration. This also makes dependent estimates provisional. It assumes current
resources stay available and no new work arrives. It makes no bookings and does not simulate
future interruptions. A paused waiting run, an offline solve or a run that is stopping can make
the estimate unavailable. Check `remaining`, `failed` and `stopped` for the actual outcome.

### watch

```text
comsolq watch [--project NAME] [--reconnect] [--after CURSOR] [--json]
comsolq watch --json
comsolq watch --reconnect --json
comsolq watch --project fan-noise --reconnect --json
comsolq watch --after CURSOR --json
```

Keep one process open to follow all jobs or one named project. With `--json`, read one complete
JSON object per line from standard output. Each line carries the latest [progress](#progress)
as `progress`. The stream stays open when the queue is empty.

1. On `type: "snapshot"`, replace your job map with `jobs`, keyed by `id`. This covers every
   active or waiting run and the recent submissions in [list](#list). Use `list --ended --json`
   for older results.
2. On `type: "update"`, replace or add each entry in `jobs` and drop the IDs in `removed`.
   A job leaving the live list can still be in history. A queue pause or history change can
   update just the summary.
3. Each job has its own `state`, `paused`, `offline`, `percent`, `step`, `stage`, `machine`,
   `priority`, `warning` and `error`. A paused job has `state: "waiting"` and `paused: true`.
   A batch member has its own ID, such as `J142.4`, and the parent ID in `batch`.

No lines are sent for clock ticks, resource samples or estimate changes alone. Stop the process
to unsubscribe. By default a slow reader can see several transitions combined. A disconnect
ends this default watch with code 5 and a JSON object with `error` and `code` in JSON mode.

Use `--reconnect` to keep the same command running across a lost connection, including when
the engine is initially unavailable. Retries start at 250 ms and back off to 5 seconds.
The command reads the queue's saved changes in order, including changes made with no clients
connected. The queue and helper must use the same protocol as the command.

- Each JSON line includes an opaque `cursor`. Apply the change and save that cursor with the
  job map. On an app restart pass it as `--after CURSOR` with the same queue and project filter.
  This enables reconnect and starts strictly after that change. With no new events the command
  waits silently. Do not compare or increment cursor strings.
- During catch-up `replayed: true` marks saved events. Each uses the progress and clock from
  when it happened. A queue engine restart adds a snapshot with `reset: "engineRestart"`
  after any retained earlier changes. Replace the map when you receive a snapshot.
- The queue keeps the last 4,096 events across all projects. If the cursor has expired or
  belongs to a different queue, a fresh snapshot with `reset: "cursorUnavailable"` signals
  that some intermediate changes may be missing. Watching continues from its new cursor.
  An invalid cursor format or unknown initial project exits with code 2.

### timeline

```text
comsolq timeline
comsolq timeline --json > runs.json
comsolq timeline --slots --json
comsolq timeline --slots --json --span 60 --compress-idle
comsolq timeline --slots --json --lane-height win=128 --lane-height mac=120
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

`--slots --json` gives the Queen view with `counts`, `schedule` and `spans`. Running jobs are in
`active`. The queued `rows` include paused jobs, priority and target. The `finished` rows show
recorded priority and the computer used. See `started`, `ended` and `elapsed` for the time columns.
Each computer in `schedule.lanes` includes these fields.

- `plotHeight`, `defaultHeight` and `minHeight` give the preferred, default and minimum plot heights
  in pixels, excluding the RAM strip. Use `--lane-height ID=PIXELS` with the lane's `id`. Repeat it for other lanes.
  This changes only the returned view. The window saves its own heights.
- `clips` shows actual runs on the shared time axis. Each concurrent job gets one row. A bar
  starts when a run starts and ends at its finish or at **Now** while running or stopping.
- `coreUsage` compares booked cores with the limit. History bars have a `cores` label and original slots in `about`.
- `meters` lists CPU, RAM, disk, GPU and Windows commit when supported. CPU gives equivalent cores
  in use out of the physical total. Its caption counts job bookings. A meter fits at its `minHeight`.
- `progress` shows current percentages in a fixed column.
- `ram` shows current system memory use and pressure. The `bars` cover the same time axis as
  the runs. See [recording](#recording) for the original readings and their units.
- `nextUp` shows one group of waiting runs that could fit together. The runner tries jobs in
  [priority order](#priorities), counting each eligible computer's full capacity once as if current
  runs had finished. **Next up** gives no start or finish times, reserves no resources and does
  not bind a job to a computer. When resources free up, the runner checks what fits then.

The command fits all history through **Now** by default (`--span 0`). Use `--span` with a value in
minutes from `spans`. The desktop presets are 15, 60, 240 and 1440. A new window starts at 15
minutes and remembers the last range, including a custom zoom from the mouse wheel. Command
options apply only to that call.

`--compress-idle` shortens gaps where all computers were idle,
including time after the last run. Gaps already narrower than a band keep their length.
With idle gaps, the span shows up to the full compressed history. See `schedule.gaps` for the
bands in view. The recorded times stay unchanged.

`schedule.clock` always gives the current time. `schedule.range` gives the real start and end
of the visible history. `showNow` says whether that history reaches the current time, and `live`
says whether the view follows the clock. When looking back, the final mark at 1 gives the
historical end time if there is room for it.

Time positions run from 0 to 1 across history alone.
Each `--focus 0.5` centres the view on the midpoint and cuts the visible duration to a quarter.
Replace 0.5 with any position.
Use `--zoom 2` to zoom in two steps or `--zoom -1` to zoom out one step. Zoom applies after
any focus. Each step halves or doubles the displayed duration. Zoom in down to 10 ms or zoom out
to the full history. On a linear axis, zooming out can also restore a wider span.
Use `--at 0.25` to keep the time a quarter of the way across in place where possible. Without
`--at`, zoom follows **Now** or uses the centre after a focus. The schedule gives this
position in `zoomAt` and the available directions in `canZoomIn` and `canZoomOut`.
Use `--earlier` or `--later` to pan after zooming.

Only the owner on the queue computer can import a complete UTF-8 export. Choose one distinct,
case-sensitive label per source queue (1 to 64 characters). Keep using the same label for later
exports. Labels ending in ` · Attempt N` and `Attempt N` itself are reserved. Only the source queue's
own jobs and interrupted attempts are copied. A repeat adds no duplicates and can fill in missing
computer details or priority from an older export. Any conflict for the same source and job ID
refuses the whole import. Imported core counts must be between 1 and 4096. Imports only add history.
They do not add jobs or computers, copy files or change what can run.

## Page Jobs

Use [list](#list) to find a job, then `show` for its details. Queen and Jobs share the same
job numbers and actions. Each page keeps its own search.

### show

| Command | Prints |
|---|---|
| `comsolq show J141` | state, percent, step, parameters, computer and why, memory, [checks](problems.md#warnings-while-a-job-runs), files, and what others did to it |
| `comsolq show FN8.2.1` | inspect runs of an experiment. Use `FN8.2.1-W` for one computer. Use the exact J number to change a run. |
| `comsolq show J141 --log` | also the last 40 lines of COMSOL's log and of the script's output; `--lines 200` for more |
| `comsolq show J141 --follow` | live startup stages, then each change of stage and each 10 % of solver progress until the job ends |
| `comsolq show J142` | a batch with one line per run: number, script, parameters, state. With `--log` also the last lines of each failed run. |

During startup, the live status shows input preparation, connection, upload and launch.
An upload percentage measures acknowledged input bytes, including verified reused files.
It does not advance solver progress. COMSOL can report several local percentages before
its first solve. The window shows the current modeling operation instead of adding these
percentages to the job. In a JSON job report, `stageLabel` gives the live text when available
and `stage` keeps the machine-readable stage. A remote startup event records the elapsed
time for each phase and the input, reused and acknowledged payload byte counts.

With `--json`, each live run in `data.jobs` includes `editState` for [guarded edits](#set).
When no computer fits, `why` gives the short reason and `holds` lists the choices checked.
Each entry names the computer ID in `machine`, the choice (`gpu` is true for GPU, false for CPU)
and the `reason`. When known, `required` and `available` are counts for `cores` and `gpuBusy`,
or GB for `memory`, `commit`, `gpuMemory`, `pressure` and `disk`. A busy GPU may name the
`blockingJob`. Offline computers have no current readings.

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

### retries

```text
comsolq retries
comsolq retries --default 1
comsolq submit solve.py --machine auto --retries 2
comsolq set J146 --retries 0
```

Read the queue default or change it for future submissions. Use `--dry-run` to preview a change.
The initial default is one retry. Each run of a batch has its own budget. Use `--retries N`
on submit, set (waiting runs) or again. Zero disables automatic failure retries.
An explicit `again` copies the previous limit unless overridden and starts a fresh budget.

A script, solver or output check failure can requeue the same job from the beginning. Check
that repeated execution is safe for any external side effects. The default machine is Auto.
Queen prefers another eligible computer with room on retry and can reuse the same one.
A named target stays fixed. Failed output checks keep exports in the attempt folder under
`other` so the next run can use the same names. Memory recovery uses the same budget. An impossible RAM
requirement or forced GPU allocation failure can end the job early. Owner stops are final.
Cutoff restarts and reconnects spend no retries. The budget counts retries already queued,
including a pending one. Use `stop` to cancel it. Read `retriesUsed` and `retries` in `show --json`.

### set

```text
comsolq set J146 [--priority high] [--cores 8] [--memory 24] [--gpu off] [--machine mac] [--retries 2]
comsolq set J146 --keep-model
```

Changes a waiting job, or the runs of a batch that still wait. `auto` gives a choice back to the runner. A
running job keeps its cores and computer, because COMSOL cannot change them. `--keep-model` and
`--keep-model off` work until the job ends.

To protect a decision based on an earlier view, save the `editState` of each run you reviewed.
Pass them as a JSON array with `--expect`. Use exact run numbers in the same order. For example,
in a shell with `jq`:

```sh
seen=$(comsolq show J146 --json | jq -c '[.data.jobs[].editState]')
printf '%s\n' "$seen"
comsolq set J146 --expect "$seen" --cores 2
```

For a group, use the same selection in both commands, such as `show J142.1 J142.4 --json`
and `set J142.1 J142.4 --expect "$seen" --priority high`. A batch number cannot stand in for its runs.
With `--expect`, give `--machine` an exact computer ID from `comsolq machine --json` or use `auto`.
Plain `set` also accepts an unambiguous name prefix.

If a run was replaced, changed state, started another attempt, lost eligibility or changed a setting
you are editing, the engine refuses the whole group. A clock tick, a new usage reading or an edit to another
setting does not invalidate the saved values. Review the conflict and use a fresh `show`
before deciding again. Never retry a refused edit by dropping `--expect`.

```text
$ comsolq set J146 --priority high --cores 8
J146 set to priority high, 8 cores
undo: comsolq undo 812
```

### move

Move waiting jobs together in their current order. Choose one place with `--first`, `--last`,
`--before JOB` or `--after JOB`. You can also set `--machine NAME` and `--priority cutoff|high|medium|low`.

Dragging a row gives it the priority of the row you drop it on. At a group boundary, use
`--priority` to choose which group to join. For example, if J145 is the last High job and J147
is the first Medium job, these two moves put J146 in the same place with different priorities.

```text
comsolq move J146 --after J145 --priority high
comsolq move J146 --before J147 --priority medium
```

The priority must fit between the new neighbours. Without `--priority`, the runner changes each
job's priority only as needed to fit. To move a lower-priority job ahead of a Cutoff, choose
`--priority cutoff` explicitly. [Cutoff](#priorities) can interrupt running jobs.

Going past jobs of others, or up to `high` or `cutoff`, is for what the owner is [waiting for](README.md#rules).

### pause and resume

`comsolq pause J146` holds back a waiting job of yours, others pass it. `comsolq resume J146` lets it go on,
also when the runner itself has paused it. Without a job both mean the whole queue, which is for the owner.
These commands do not suspend running Python processes.

### stop

| Command | Effect |
|---|---|
| `comsolq stop J141` | Removes a waiting job. Stops running COMSOL and keeps solved steps. Terminates running Python without a checkpoint. |
| `comsolq stop J141 --waiting-only` | Removes jobs only if all selected runs are still waiting. If one has started or been replaced, nothing changes. |
| `comsolq stop J141 --kill` | Ends it at once and keeps nothing. |
| `comsolq stop J141 --note "The gap must be 0.4 mm"` | Tells the agent that handed it in why. |
| `comsolq stop --mine` | Stops all waiting and running jobs of your project, also those of other agents. |

Use current IDs. An explicit stop, including `--kill`, refuses an old run number or a batch
containing a replaced run. Check `show` before choosing which current runs to stop.

### again

```text
comsolq again J139 [--retries 1] [--cores 4] [--memory 24] [--machine mac] [--gpu off] [--priority high] [--keep-model]
```

Queues the same script and parameters once more, with other settings if given. It solves from the beginning.
A running job is stopped first. Check for a partial model before relying on saved steps. This is also the only way to change the cores or
the computer of a running job.

Keep the new number from the answer. Suppose `again J142.4` creates `J151`.

| Command | Which run or folder |
|---|---|
| `wait J142`, `fetch J142 --to DIR` | The whole batch with J151 in place of run 4. |
| `wait J142.4`, `fetch J142.4 --to DIR` | J151. Plain `set`, `move`, `pause` and `resume` also follow replacements. |
| `set J142.4 --expect … --cores 2` | Refused. Review J151 before choosing to edit it. |
| `stop J142.4`, `again J142.4` | Refused. Use J151 explicitly. |
| `clean J142 model --dry-run` | Only the original J142 folder. J151 has its own folder. |

Each rerun keeps its original project name and folder, even with `--any`. Run jobs with different
project names or folders separately.

### undo

`comsolq undo 812` takes back one command. Its number is in the answer to that command.

| Command | Can be taken back |
|---|---|
| `set`, `move`, `pause`, the removal of a waiting job | until the job starts |
| `clean` | for 10 minutes, always as a whole |

## Page Projects

### project

Register a code once on the shared queue. Use one or more English letters. The queue
stores them in uppercase. Put the same `comsolq.toml` in the project root on each computer.

```toml
[project]
code = "FN"
name = "fan-noise"
```

```text
comsolq project register
comsolq project register --code FN --name fan-noise
comsolq project list --json
```

The two registration commands are alternatives. Use `list` to check the saved codes.
Without a name in either place, registration uses the project
folder name. Keep the name and code consistent. The project still owns its jobs through
the submitting folder and computer. Registration does not grant access to other folders.
A first numbered submission can also register the project if it supplies both code and name.

**Choose a number.** In `FN8.2.1`, 8 is the round, 2 the task and 1 the parameter set.
All three numbers are required in an ID. In a single run with just `--round 8`, task and
set default to 1. Use `--new-round` once for a new batch, then save the allocated round.
A preview does not reserve numbers. These examples are independent previews.

```text
comsolq submit TipSweep.java --experiment FN8.2.1 --machine win --dry-run
comsolq submit TipSweep.java --round 8 --task-key blade --set-key fine --machine win --dry-run
comsolq submit TipSweep.java --new-round --each "length=60[mm],70[mm]" --machine win --dry-run
```

**Compare computers.** Only with approval for both computers, use
`comsolq submit TipSweep.java --experiment FN8.2.1 --machines win,mac --dry-run`.
One batch contains a run per target. While waiting, the experiment has no device suffix.
Once a solve starts, the actual computer gives it a code such as `FN8.2.1-W` or `FN8.2.1-M`.
A retry can have another attempt on the same J number. An explicit [rerun](#again)
gets a new J number and keeps the experiment. Save both numbers in reports.

**Generate a sweep.** A project decides which designs are tasks and which conditions are
parameter sets. Use stable keys in `--runs plan.csv` to repeat a selection in any order.
For numbered runs the runner takes these two columns out before passing parameters to COMSOL.

```csv
task_key,set_key,length,hmax
blade,fine,60[mm],2[mm]
blade,coarse,60[mm],3[mm]
cover,fine,70[mm],2[mm]
```

Run `comsolq submit TipSweep.java --round 8 --runs plan.csv --machine win --dry-run`.
Give each key in the table or on the command line, never both. Without explicit numbers
or keys, multiple files use file names for tasks, and sweeps use parameter combinations
for sets. A changed input under an existing experiment ID is refused. Choose a new set,
task or round for changed work. Keep J numbers for controls, file paths and exact history.

**Link an old job.** Existing jobs keep their J numbers and paths. To add an experiment
to a finished run, first register its project. Check the original inputs and actual computer,
then preview the link in the submitting project.

```text
comsolq project link J142.4 --experiment FN8.2.1 --dry-run --json
```

Name one local job or one member, never a whole batch. The registered name must match
the job's original project name, even with `--any`. The runner refuses missing input
hashes and old batches with multiple scripts because it cannot identify the exact inputs.
Check the device code carefully.
An old attempt without a saved code uses the computer's current registered code.
Remove `--dry-run` only after checking the match. Repeating the same link is safe.
Conflicting links are refused. The command does not rename or rewrite evidence files.

### projects

```text
comsolq projects --json
comsolq projects fan-noise --json
```

Without a name, get an array of project names, summaries and issues. Give the exact display name
for one project's counts, visible rows and storage. See the [project fields](cli-api.md#projects).
Use `comsolq progress --all-projects --eta --json` for numeric progress and time left.

## Page Files

Every job has one folder, a batch as well. In it are five kinds of files:

| Kind | Files |
|---|---|
| `original` | the script or model file and its input files, as they were handed in |
| `results` | declared Python outputs, or the listed COMSOL files and other tables, pictures and animations it wrote |
| `model` | the solved model if it was kept; `partial.mph` of a failed or stopped run |
| `logs` | the Python or COMSOL log, the runner log and processor and memory readings |
| `other` | everything else, such as compiled classes and recovery files |

Ask for `--keep-model` if you need a solved model. Use `files` to see what remains after a run.

### files

| Command | Prints |
|---|---|
| `comsolq files` | every folder with the size of each kind, newest first, and the free disk |
| `comsolq files J142` | the folder path and each file's kind, relative name and size. Add `--json` for the `unfetched` flag. |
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
- Numbered runs include [experiment.json](cli-api.md#experiment-numbers) beside their outputs.
  Keep this file with the evidence. Existing J folder names stay the same.
- A failed or stopped run is copied only when you name it, and the answer says that it is unfinished. What was
  solved is its model: `comsolq fetch J147.2 model --to DIR` brings [`partial.mph`](problems.md#failures).
- If a file with other contents is already there, nothing is copied and the answer names it (exit code 2),
  unless you add `--replace`. `runs.csv` is the runner's own table: each `fetch` adds its runs or renews
  their lines.
- On a helper, files go to the receiving computer. The queue marks results fetched only after
  the receiver confirms the checked copies. Only fetched results may be [cleaned](#clean) without asking.

### clean

```text
comsolq clean --file PATH [--file PATH ...] [--unfetched] (--dry-run | --preview TOKEN)
comsolq clean JOB ... KIND ... [--unfetched] [--dry-run | --preview TOKEN]
comsolq clean --older 30d KIND ... [--unfetched] [--dry-run | --preview TOKEN]
```

For individual files, use `comsolq files J142 --json` and join `folder`, each file's `category`
and its `name` with forward slashes. Keep the run folder in a batch name. Repeat `--file`
once per path. Do not mix exact paths with job arguments, kinds or `--older`.

Exact paths require a preview. Review the files, bytes and notes from `--dry-run`. Repeat the
same selection in the same order, replacing `--dry-run` with `--preview TOKEN` from the answer
(`data.preview` in JSON). A changed selection or file invalidates the preview.

```text
comsolq clean --file J142/logs/J142.1/runner.log --file J142/logs/J142.2/runner.log --dry-run
comsolq clean --file J142/logs/J142.1/runner.log --file J142/logs/J142.2/runner.log --preview TOKEN
```

Use the same preview steps for whole kinds, starting with `comsolq clean J139 J141 model other --dry-run`.
Cleaning the original folder after `again` leaves the replacement folder alone. Use `comsolq undo`
with the change number within 10 minutes to restore the files.

- `--older 30d` means every job of your project that ended before. Another project needs `--any`.
- `all` stands for all five kinds.
- Files of waiting and running jobs are protected. Select only finished jobs for removal.
- Results that were never fetched stay. `--unfetched` deletes them too: then nobody has them any more.
- The job itself stays in the list, with its parameters, times and peak memory. `comsolq again` still
  needs the original inputs. If cleaned, retry from the original computer and project with
  unchanged inputs. A helper also needs its saved receipt for each input.

## Page Settings

Settings belong to the owner. Agents only read them, unless the owner asks for a change. The one exception is
`comsolq engine start` after [exit code 5](problems.md#the-runner-itself).

### python

`comsolq python [--json]` lists the environments reported by each computer. Check the name,
Python version, platform, packages and any error before submitting. Only use scripts and
modules you trust. The owner configures interpreters on each computer in `python.json` in
the engine home. A job cannot install packages through `--requires`.

```text
comsolq submit solve.py seed_id=S001 --python science --requires numpy,scipy --input mesh.npz --output result.json --cores 1 --memory 3 --machine auto --request-id fan-S001 --json
```

The script reads `json.loads(os.environ["COMSOLQ_PARAMS"])` as a dictionary of strings.
Read and write plain file names in the working folder. The script may print
`COMSOLQ_PROGRESS 42 Assembling` with flushing. Exit successfully and produce every
declared result. Check `show ID --log` for failures. Use `watch --reconnect --json`
and `fetch J142.4 --to results` to read one finished run while others continue.
See the [Python job guide](python.md) for setup, example code and recovery.

### recording

```text
comsolq recording [--machine NAME] [--interval 2|5|10] [--on|--off] [--json]
```

With no change options, read the recording settings and current system memory use and pressure
for each computer. Select one with `--machine NAME`. A change requires a computer. Add `--json` for the following fields.

| Field | Meaning |
|---|---|
| `recording` | Map by machine ID to `enabled` and `interval` in seconds. The default is on every 5 seconds. |
| `now` | Queue time in seconds since the Unix epoch. |
| `current` | Latest reading by computer ID, or `null` when unavailable. Each reading has `atMs`, `usedMb`, `totalMb` and `pressure`. |
| `memoryHistory` | Up to 25 hours per computer. Each sample is `[time in milliseconds, used RAM in MB, total RAM in MB, pressure]`. Older intervals keep the reading with the highest pressure, then the highest fraction of RAM used. |

Pressure levels are `normal`, `hold`, `freeze` and `stop`. RAM and Windows Commit have independent pressure levels.
The `commit` map reports `atMs`, `freeMb`, `limitMb` and `pressure` or null on hosts without data.
Windows Commit is diagnostic for ordinary jobs. Probes and retries after allocation failures check Commit headroom. Memory freezes and stops require both high system RAM and a job over its RAM budget. Earlier saved pressure samples retain their original meaning.

Only change settings at the owner's request. Use `comsolq recording --machine win --on --interval 2 --dry-run`
to preview. Omitted settings stay unchanged. `--off` pauses new history samples. Current readings
and memory protection continue, and older readings expire on schedule.

### machine

| Command | Effect |
|---|---|
| `comsolq machine` | every computer: address, what it has, its limits, what COMSOL and other programs use now, what runs there, and why it takes no jobs if it takes none |
| `comsolq machine win --cores 20 --memory 70` | Set this computer’s total budget for concurrent job bookings. The budget can reach 1.5 times installed RAM, rounded down to whole GB. Use `--memory max` for installed RAM. |
| `comsolq machine win --memory-hold 90 --memory-freeze 95 --memory-stop 97` | Set whole percentages of system RAM used. Use 1 to 100 with Hold < Freeze < Stop. These are the defaults. |
| `comsolq machine win --gpu off`, `--gpu on` | whether COMSOL may use the GPU |
| `comsolq machine win --code W` | assign a unique code for future experiment labels. Start with a letter, then use letters or digits. Previous attempts keep their original codes. |
| `comsolq machine win --keep-free 50` | GB of disk that stay free. Below that nothing new starts there. |
| `comsolq machine mac --pause`, `--resume` | no new jobs there; running ones finish |
| `comsolq machine mac --stop-helper` | Stop taking new jobs there immediately. Stop the helper once current jobs and file transfers finish. |
| `comsolq machine mac --reconnect` | Cancel a pending stop while work finishes, or reconnect a registered helper that is offline. |
| `comsolq machine add "Lab PC" --ssh lab` | Connects a helper over SSH. A first add by the owner can install a supplied Mac package. |
| `comsolq machine mac --ssh ADDRESS` | changes its address. In the same way `--name`, `--comsol FOLDER` for where COMSOL is, `--folder FOLDER` for where its jobs run. |
| `comsolq machine check mac` | whether it answers, and which COMSOL is there |
| `comsolq machine remove "Lab PC"` | Takes it out of the settings. Refused while jobs run there. |

Default codes are W for Windows, M for Mac, L for Linux and D for other systems. Additional
computers can have codes such as W2. A code saved on an attempt cannot move to another computer.

Only the owner on the queue computer can use `--stop-helper` or `--reconnect`. Use one at a time
with `machine NAME`, without other machine changes. Both support `--dry-run`. Check progress with
`comsolq machine`. After a confirmed stop the helper stays stopped until reconnected. Its pause
setting and history stay intact.

**Add a helper from the queue computer**

Use a trusted SSH alias such as `lab` with a verified host key and non-interactive login.
The queue opens a management SSH connection and a separate SSH connection for each remote
attempt. Each runs `.comsol-runner/bin/comsolq bridge` on the helper. Use matching runner versions.
Update the queue and helpers together for bridge protocol 6. Each connection carries
binary file blocks, with compression when useful. Shared inputs are verified in a private
folder for every attempt. Running jobs send new log bytes on their own connections. The queue keeps the latest 256 KiB of
each log for `show --log` until the verified result files arrive. Set installation and storage paths from the queue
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

For the experiment-number upgrade, wait until the current batch, its transfers and any
project automation have finished on every computer. Confirm no work is still running,
waiting or unconfirmed. Upgrade the queue, helpers, commands and windows together.
See the [upgrade checks](../testing.md#experiment-number-upgrade).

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

This maps the [app preview](../../design/app.html) to commands.

| On the page Queen | Command |
|---|---|
| Running and queued jobs, Finished section | `comsolq list`, `comsolq list --ended` |
| History, progress and Next up | `comsolq timeline --slots --json`, [zoom and pan](#timeline) |
| "1 hour" and "Compress idle" | `comsolq timeline --slots --json --span 60 --compress-idle` |
| RAM history and pressure | `comsolq recording --json` |
| "Stop helper", "Cancel stop" or "Reconnect" | `comsolq machine mac --stop-helper`, `comsolq machine mac --reconnect` |
| Search field, a project, "failed" | `comsolq list` with `--search blade`, `--project fan-noise`, `--state failed` |
| Drag a waiting row or use arrow keys on its handle | `comsolq move J146 --after J145 --priority high` when J145 is in the [High group](#move) |
| What would happen, while dragging | the same command with `--dry-run` |
| Several ticked jobs | use several numbers with `comsolq set`, `move`, `pause` or `resume` |
| "Pause" or "Resume" beside "Run timeline" | `comsolq pause`, `comsolq resume` |

| On the page Jobs | Command |
|---|---|
| Find a job, filter by status | `comsolq list --search blade`, `comsolq list --state waiting`, `comsolq list --ended --state failed` |
| Open a job or a run, see its log | `comsolq show J141 --log`, `comsolq show J142.4 --log` |
| Show files | `comsolq files J142` |
| Change computer, cores, priority, memory or GPU | `comsolq set J146 --priority high` |
| "Keep the solved model" | `comsolq set J146 --keep-model` |
| "Start next" | `comsolq move J146 --first` |
| "Pause", "Resume" | `comsolq pause J146`, `comsolq resume J146` |
| "Stop, keep the solved steps", "Stop, keep nothing" | `comsolq stop J141`, `comsolq stop J141 --kill` |
| "Remove" | `comsolq stop J141 --waiting-only` |
| The line for the agent there | `comsolq stop J141 --note "The gap must be 0.4 mm"` |
| "Run again" | `comsolq again J139` |
| "Undo" | `comsolq undo 812` |

| On the page Files | Command |
|---|---|
| Search the tree, sort by size | `comsolq files --search blade`, `comsolq files --sort all` |
| Expand a job, get paths | `comsolq files J142 --json` |
| Select jobs and limit by kind | `comsolq clean J139 J141 model other --dry-run` |
| Select individual files and choose "Remove" | `comsolq clean --file J141/logs/runner.log --dry-run`. Repeat `--file` for more [paths](#clean). |
| Confirm in the dialog, then undo | Replace `--dry-run` with `--preview TOKEN`. To restore the files, run `comsolq undo NUMBER` within 10 minutes. |

| On the page Settings | Command |
|---|---|
| The cards | `comsolq machine` |
| Project and computer codes | `comsolq project list`, `comsolq project register --code FN --name fan-noise`, `comsolq machine win --code W` |
| Timeline range, RAM and Next up | `comsolq timeline --slots --json --span 15` returns both series. The window saves visibility locally. |
| Recording and sample interval | `comsolq recording --machine win --on --interval 5`, `comsolq recording --machine win --off` |
| Drag the white line or type a budget | `comsolq machine win --cores 20`, `comsolq machine win --memory 52` |
| GPU, "keep ... GB free" | `comsolq machine win --gpu off`, `comsolq machine win --keep-free 50` |
| "Takes new jobs" | `comsolq machine mac --pause`, `comsolq machine mac --resume` |
| "Stop helper", "Cancel stop" or "Reconnect" | `comsolq machine mac --stop-helper`, `comsolq machine mac --reconnect` |
| SSH address, COMSOL folder, job folder | `comsolq machine mac --ssh ADDRESS --comsol FOLDER --folder FOLDER` |
| "Check" | `comsolq machine check mac` |
| "Add a computer" | `comsolq machine add "Lab PC" --ssh lab` |
| "Remove" | `comsolq machine remove "Lab PC"` |
| "Start it", when the engine does not answer | `comsolq engine start` |
