# Running COMSOL: guide for AI agents

> **Status 2026-12-22: planned.** The engine and `comsolq` are not built yet
> ([roadmap](../../plan/roadmap.md)). As long as this note is here, run COMSOL as your project's
> `AGENTS.md` says. The script rules can be followed already.

You write scripts, or take COMSOL model files, hand them in and end your turn. You are told once, when
everything you handed in together has ended, or earlier if nothing of it can go on without you. The
runner decides when and on which computer each job runs, with how many cores, how much memory and
whether on the GPU. It watches the runs, checks the output files and keeps them until you fetch them.
What the model is about does not matter to it.

You control it with one command, `comsolq`, on every computer in the same way. The owner has a window with
three pages for the same things: queue, files, settings. What you change shows there within seconds, and
what the owner changes counts for you.

```text
 you:     A.java B.java --submit--> J146    end your turn        told once --> fetch --> your project
                                     |                               ^
 runner:                    checks, compiles, measures,              |
                            queues, places, runs, watches -----------+
```

## The four steps

1. **Write the script** from the example [TipSweep.java](TipSweep.java). It starts with two comment
   lines and prints three lines for the runner: [script.md](script.md). A finished `.mph` can be
   [handed in without a script](script.md#a-model-file-instead-of-a-script).
2. **Submit it.** Put parameters with brackets in quotes.

   ```text
   $ comsolq submit TipSweep.java "length=60[mm]"
   J146 submitted: TipSweep, length=60[mm], project fan-noise
   starts now on Windows with 16 cores and the GPU, done about 14:21
   memory: 16 GB until its solver says what it needs
   next: start "comsolq wait J146" as a background command and end your turn
   ```

3. **End your turn.** [Being told](#being-told) says what you have to do for it. Claude Code gets the
   answer of this command:

   ```text
   $ comsolq wait J146
   J146 has ended: done, 25 s, 2 files
   next: comsolq fetch J146 --to DIR
   ```

4. **Fetch the results.**

   ```text
   $ comsolq fetch J146 --to results/tip
   2 files copied to results/tip: tip.csv, field.png
   ```

## Rules

1. **Start COMSOL only through `comsolq`.** The runner cannot plan for a run started by hand. It
   counts such a run as another program and gives its own jobs fewer cores and less memory. Call
   `comsolq` on a line of its own, without pipes, variables or redirection: Codex lets only such a line
   out of its sandbox.
2. **Let the runner choose** computer, cores, memory and GPU. Fix them only for a reason, such as a
   speed measurement. The runner learns from the solver itself how much memory a model needs
   ([memory.md](memory.md)).
3. **What belongs together is one batch.** Use `--each` for many values, and name several files in one
   `submit`. Not a loop: you would get ten messages instead of one.
4. **Priority `high` and `move --first` are for what the owner is waiting for.** Use `low` for what can
   wait until the night. Everything else stays `normal`. If you are in a hurry yourself, pause or move your
   own waiting jobs.
5. **Do not ask again and again.** You are told. `show` and `list` in a loop only cost you turns.
6. **Only `done` counts.** COMSOL also ends without an error when a result is missing. What a failed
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

| You are | Do this after `submit` |
|---|---|
| **Claude Code** | Start `comsolq wait J146` as a background command and end your turn. When it ends, you go on by yourself. In a session without a person (`claude -p`, cloud) add `--for 25m`: background commands are ended there after 30 minutes. |
| **Codex** | End your turn. The runner puts its message into your session. Then read it with `comsolq inbox`. |
| **anything else** | Call `comsolq wait J146 --for 4m`, and repeat it while the exit code is 4. |

- **One message for everything you handed in together,** after the last run. It says how many are done,
  what failed and why, and names the next command. A failed run does not end the others.
- **Earlier only if you are needed:** the first runs of a batch failed for the same reason, or the last run
  that is going has a [warning you can act on](problems.md#warnings-while-a-job-runs), for example that it
  seems stuck. As long as other runs of the same batch go on, this waits. To see the first result before the
  others take hours, submit with `--tell first`.
- **What waits for the owner is not reported,** such as a paused queue or a computer that is offline.
  The owner sees it in the window, and your jobs go on afterwards. When the time of `--for` is over,
  the answer says what they wait for.
- **If your session is closed,** the message waits for the next session in this project. It stands at
  the beginning of the first answer of `comsolq`.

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
| see progress, time left and checks, or which run of a batch is which file | `comsolq show J146` |
| change priority or cores while it waits | `comsolq set J146 --priority high --cores 8` |
| run it next, also before other projects | `comsolq move J146 --first` |
| hold back a waiting job or batch, and let it go on | `comsolq pause J146`, `comsolq resume J146` |
| stop it and keep what is solved | `comsolq stop J146` |
| stop all jobs of your project | `comsolq stop --mine` |
| run it once more with other settings | `comsolq again J146 --memory 40` |
| take back your last change | `comsolq undo 812`, with the number from its answer |
| see what takes space in the job folders | `comsolq files --mine` |
| delete solved models and rests of several jobs | `comsolq clean J139 J141 model other` |
| see how busy the computers are | `comsolq machine` |
| read again what the runner told you | `comsolq inbox --all` |
| know what has ended while you were away | `comsolq list --ended --last 1d --mine` |

All commands and options: [commands.md](commands.md). Every command also answers in JSON with
`--json`. `comsolq help agent` prints this page.

## For the owner

Once the runner is in use, two things are needed once:

1. In the `AGENTS.md` of each project, with the real path of this file:

   ```text
   ## COMSOL
   Run COMSOL only through `comsolq`. Read PATH/docs/agents/README.md first.
   ```

2. For Codex on Windows, in `~/.codex/rules/default.rules`, so that `comsolq` may leave
   [its sandbox](../../research/notes/agent-messages.md#from-inside-a-sandbox):

   ```text
   prefix_rule(pattern = ["comsolq"], decision = "allow")
   ```
