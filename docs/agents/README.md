# Running COMSOL and Python jobs

Use `comsolq` inside the project on the queue computer or a connected helper. One engine
owns the queue and checks the files. Closing the window leaves jobs running.

```text
project -> submit -> queue -> COMSOL or Python on the selected computer
project <- fetch  <- queue <- results and logs
```

[Windows checks](../testing.md) cover real local CPU, GPU and model runs and a controlled engine
restart. Two local engines with simulated solves exercise the helper link. Real remote COMSOL
solves, login and external notifications still need verification.

**For Python**, read the [job guide](python.md) or run `comsolq help python`. Check the available
environments with `comsolq python --json`. Run only trusted code. Keep an optimizer's state outside
the runner. Save a unique `--request-id` before submitting and the returned J numbers afterwards.
Use [watch](cli-api.md#watch) and fetch each completed member as it finishes.

**Ask before running COMSOL on another computer.** Check `comsolq machine` first. If only local
work is approved, submit on the queue computer and pin the solve with `--machine NAME` using its
own name. On a helper even a preview can send inputs to the queue computer for COMSOL checks.
The four steps below assume a single computer or permission for all eligible computers.

## The four steps for COMSOL

1. Write a [script](script.md) using [TipSweep.java](TipSweep.java) or choose a
   [model file](script.md#a-model-file-instead-of-a-script).
2. Run `comsolq submit TipSweep.java "length=60[mm]"`. Quote values with brackets. Save the job
   number from the answer and replace `J146` below with that number.
3. Run `comsolq wait J146`. Use a background command if your client can return its result.
   Check the [exit code](#being-told) before continuing.
4. Run `comsolq fetch J146 --to results/tip` to copy completed results into the project.
   Check failures with `comsolq show J146 --log`.

For a sweep or a comparison across computers, [register a project code](commands.md#project)
and submit with a round. For example, `FN8.2.1` groups the first parameter set of task 2 in
round 8. Keep the returned J numbers for `wait`, `fetch` and any changes. Several runs can
share the same experiment, even on the same computer.

## Working from a helper

Run the same four commands from the helper project. The helper sends the script or model,
declared input files and any `--runs` CSV to the queue. The queue computer checks the inputs and
handles file measurements. The solver can run on either computer. A relative `fetch --to`
path is on the computer where you type the command.

`--mine` means this project root on this computer, including other sessions in it. A checkout
on the queue computer is a different project even if the path matches. Use `wait ID` across
computers. Return to the original project for its inbox or to restore cleaned inputs with
`again`. If the link drops, check `list` and `show ID` after reconnecting before repeating a
change. There is no second queue on the helper.

## Rules

1. **Start COMSOL only through `comsolq`.** The runner can only schedule jobs it knows about.
2. **Let the runner choose** computer, cores, memory and GPU. Fix them only for a reason, such as a
   speed measurement. The runner learns from the solver itself how much memory a model needs
   ([memory.md](memory.md)).
3. **What belongs together is one batch.** Use `--each` for many values, and name several files in one
   `submit`. This gives you one number to wait for.
4. **Leave priority at `medium` for ordinary work.** Use `low` for work that can wait and `high` or
   `move --first` for work the owner is waiting for. [`cutoff`](commands.md#priorities) can interrupt
   other runs. They lose their progress and restart from scratch.
5. **Wait for changes.** Use `wait` instead of calling `show` or `list` in a loop.
6. **Only `done` counts.** A process can exit successfully when a result is missing. What a failed
   or stopped job leaves behind is unfinished. Say so wherever you use it.
7. **Leave alone what is not yours:** jobs of other projects, settings, and pauses of the queue or of a
   computer. `--any` is for when the owner asks for it. Your own waiting jobs you may pause and resume.
   You may [start the engine](problems.md#the-runner-itself), but not stop it.
8. **Look before you stop.** A warning is a hint. Read `comsolq show ID --log` first.
9. **Change nothing in the job folders** or in `~/.comsol-runner/`. You may read there, but every question
   has a command.
10. **Clean only in your own project,** and results only after you have fetched them. Whether results that
    nobody fetched may go (`--unfetched`) is for the owner to say. The same goes for keeping a solved model
    (`--keep-model`), because it can take 1 GB, and for deleting one that was kept.

## Being told

**Use `comsolq wait J146` in any client.** For a time limit use `comsolq wait J146 --for 25m`.
Wait again after code 4. A batch normally reports once at the end. Use `--tell first` or
`--tell each` on submit for earlier results. A [warning or question](problems.md) can also
interrupt a wait. Use `comsolq inbox` for unread messages and `comsolq inbox --all` for recent ones.

- **Codex** can receive a short notice if the owner sets `COMSOLQ_CODEX` in the engine environment
  before startup. Use an absolute path to the executable (`.exe` on Windows). This requires
  `CODEX_THREAD_ID`, the default home and both `COMSOLQ_HOME` and `COMSOLQ_REPLAY` unset.
  Helper sessions cannot receive this notice.
  A queued notice leaves the message unread. Read it with `comsolq inbox`.
- **Claude Code** can use [a hook](../../research/notes/agent-messages.md#claude-code) with
  `comsolq wait --wake` and `CLAUDE_CODE_SESSION_ID`. See [wait](commands.md#wait).
- **Other clients** can wait by number and read the inbox. An untagged session uses the
  project's untagged inbox. Terminal session IDs keep their own messages separate.

Live wake delivery has not been verified. Keep the job number even if notifications are configured.
See [inbox](commands.md#inbox) for how unread messages pass to another agent.

| Exit code of `wait` | Meaning | Next |
|---|---|---|
| 0 | all done | `comsolq fetch J146 --to DIR` |
| 1 | all ended, at least one failed | The message names the failed runs: `comsolq show J142.7 --log`, then [problems.md](problems.md#failures). `fetch` brings the others. |
| 2 | refused, for example an unknown job number | read the message |
| 3 | all ended, none failed, one was stopped or removed | If it was not you, do what the note says. Without a note ask before you start it again. |
| 4 | not all have ended | read what it says, for example a first result, then `wait` again |
| 5 | the engine cannot be reached | [problems.md](problems.md#the-runner-itself) |
| 6 | you are needed: a question about the rest of a batch, or a warning about the last run that is going | [problems.md](problems.md#questions-to-you) |

## Often needed

| You want to | Command |
|---|---|
| try several values | `comsolq submit Ring.java --each "gap=0.4[mm],0.5[mm],0.6[mm]"` |
| hand in several files as one batch | `comsolq submit Ring.java Arm.java plate.mph` |
| know how much memory a model needs | `comsolq measure Ring.java`, or look in the [table](memory.md#table) |
| run a model file with another value | `comsolq submit plate.mph "gap=0.6[mm]"` |
| know when a job would start, without submitting it | `comsolq submit Ring.java --dry-run` |
| see the queue | `comsolq` |
| read overall progress | `comsolq progress --json`, or add `--project fan-noise` |
| check one batch or all projects with time left | [`comsolq progress --batch J142 --eta --json`](commands.md#progress) or `comsolq progress --all-projects --eta --json` |
| keep a dashboard up to date | [`comsolq watch --json`](commands.md#watch) gives a snapshot and then one line per update |
| catch up after losing the connection | [`comsolq watch --reconnect --json`](commands.md#watch) resumes automatically. Save the cursor for `--after` across app restarts |
| see running, queued and finished jobs with the last hour of the timeline | `comsolq timeline --slots --json --span 60` |
| see progress, time left and checks, or which run of a batch is which file | `comsolq show J146` |
| change priority or cores while it waits | `comsolq set J146 --priority high --cores 8` |
| try it first, also before other projects | `comsolq move J146 --first` |
| hold back a waiting job or batch, and let it go on | `comsolq pause J146`, `comsolq resume J146` |
| stop it and keep what is solved | `comsolq stop J146` |
| stop all jobs of your project | `comsolq stop --mine` |
| run it once more with other settings | `comsolq again J146 --memory 40` |
| take back your last change | `comsolq undo 812`, with the number from its answer |
| see what takes space in the job folders | `comsolq files --mine` |
| preview removal of solved models and other files | `comsolq clean J139 J141 model other --dry-run` |
| remove one file | `comsolq clean --file J141/logs/runner.log --dry-run`, then [confirm the preview](commands.md#clean) |
| see how busy the computers are | `comsolq machine` |
| inspect current RAM use, pressure and recent history | [`comsolq recording --json`](commands.md#recording) |
| read again what the runner told you | `comsolq inbox --all` |
| know what has ended while you were away | `comsolq list --ended --last 1d --mine` |

See the [command guide](commands.md) for options. The [CLI and JSON reference for apps](cli-api.md)
covers response fields, exit codes and [reconnecting with a saved cursor](cli-api.md#reconnect-and-replay).
`comsolq help agent` prints this page.

## For the owner

Put `comsolq` on the command path and point each project's `AGENTS.md` to this guide.
See [adding a helper](commands.md#machine) and [engine setup and recovery](commands.md#engine) for installation and backups.
If a sandbox blocks the command, check the user account and permissions before granting access.
