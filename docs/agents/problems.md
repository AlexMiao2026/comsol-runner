# When something goes wrong

Start with `comsolq show ID`. It names the stage, the reason and, for a running job, every check.
`comsolq show ID --log` adds the last log lines. The examples below illustrate possible causes.
Use `comsolq wait ID` for updates. [External notices](README.md#being-told) need setup.
For Python, check [environment, script and output errors](python.md#troubleshooting).

## Warnings while a job runs

A warning stops nothing. The final message lists what you have not heard yet. You are told earlier, with
exit code 6, only when it helps. To go on waiting, call `comsolq wait` again.

| Warning | You are told | What it means | What to do |
|---|---|---|---|
| `May be stuck: no log line and no processor use for 5 minutes.` | when no other run of the same batch goes on. Those that wait do not count: they may wait for this one. | COMSOL does nothing any more. In 49 recorded runs it was never idle even for 15 seconds. | See in the log where it stopped. Then `comsolq again J144`: it stops the job and queues it once more. If it stops at the same place again, tell the owner. |
| `Hard to converge: one solve is at iteration 15.` | when it is the last run | COMSOL gives up at 25. In the recorded runs, all 3 that failed got to 15, but only 6 of 181 good ones. | Let it go on if this setup got through before. Otherwise stop it and use smaller load steps, or start from the last solved state. |
| `Booked the GPU but does not use it.` | when it is the last run | COMSOL's log does not name the cuDSS solver. The results are right, but it is slower and blocks the GPU for others. | If much is left: stop it, and choose cuDSS on every direct solver when the script gets `gpu=on` ([how](script.md#the-gpu)). |
| `Works on the disk: the model needs more than the 64 GB of RAM.` | when it is the last run | COMSOL has moved the numbers of its solver to the disk. The results are right, but in a test it took 5 times as long. | If much is left: stop it, then [make the model smaller or choose the disk in the script](memory.md#too-large-for-every-computer), which took only twice as long. |
| `Uses 21 GB, more than the 16 GB booked.` | at the end | After the first solve, use exceeded the current booking by more than 1 GB. Smaller increases still raise the booking quietly. | Nothing, [the runner deals with it](memory.md#when-the-estimate-was-wrong). The next run of this setup knows it. |
| `Takes 1.8 times as long as usual.` | at the end | Usually other programs on that computer, or the GPU is not used. | `comsolq machine` shows what other programs take now, `usage.csv` among the job's logs what they took during the run. Tell the owner if they are the cause. |

## Questions to you

Exit code 6 without a warning: what is left of your batch waits until you decide. You are asked when
nothing else of it goes on. Runs that are done can already be fetched.

| Message | What to do |
|---|---|
| `J146: the first 2 of 8 runs failed for the same reason. The script stopped: Entity has no selection. The other 6 are paused.` | Usually the script is wrong: fix it, `comsolq stop J146`, submit the batch again. If only these two are special: `comsolq resume J146`. They are not paused a second time. |

## Failures

| Stage | Message | What to do |
|---|---|---|
| not queued | `submit` refuses the script and names the line | Fix it and submit again. |
| not queued | `The name hmx does not occur in TipSweep.java.`, or for a model file `The model has no parameter lenght. It has [length, hmax].` | A mistyped parameter. |
| not queued | `Two exports of the model write field.png.` | They would overwrite each other. Give them different names in the model. |
| start | `The script stopped:` with your own sentence, such as `Mesh quality 0.02 is below 0.04.` | Your own check failed. In 45 recorded failures this was the most frequent reason. |
| start | `Cannot read the array length because "args" is null` | The script was started without parameters ([what to do](script.md#parameters)). |
| start | `Entity has no selection` | A selection is empty, often after a change of the geometry. Print the number of selected faces before you solve: `model.component("comp1").selection("root").entities(2).length`. |
| start | `Unknown property`, `Failed to generate mesh` | COMSOL's text names the feature. |
| run | `The solver did not converge at load step 18 of 24.`, or inside a load ramp `... at load = 0.36.` | Use smaller steps or a better start. More cores do not help. The steps solved so far are in `partial.mph`. |
| run | `Too large for every computer: its solver asked for 62 GB. COMSOL may use 52 GB locally.` | It was ended before the memory ran out. [Make it smaller](memory.md#too-large-for-every-computer) and submit it. Unchanged it fails at once. |
| run | `Out of memory` | The runner has already tried it again: with 1.5 times the memory, or without the GPU if the memory of the GPU was full. The model is [too large](memory.md#too-large-for-every-computer). |
| any | `access denied` | The script uses a file, a setting or the environment through Java ([what is allowed](script.md#files)). |
| check | `strain.png was not written.` | COMSOL ended normally but the file is missing. Is the name in the script exactly the one under `//RUN out`, with `./` in front? If it is, see in the log whether the export ran: a picture shows as `Generating image`. |
| check | `tip.csv holds no numbers.`, `field.png is blank.` | The export ran before the solve, on an empty selection, or on the wrong data set. |

- **A failed job is not run again by itself**, because it would fail again. Fix the cause and `submit`
  the changed script. Use `again` only when the script itself was right. Three things start again without
  asking you: a run whose memory was not free, one that ran out of memory later, and one that ended because
  the computer restarted.
- **After a change submit the whole batch again.** With one script and many values all of them run
  again, so that they come from the same script; `comsolq stop J147` first ends what is left of the
  old batch. With several files only the changed ones run, and the answer names the job that has the
  others.
- **A file is gone:** `comsolq show J139` says who deleted it and when. `comsolq again J139` makes it
  once more.
- **`partial.mph`** is the model with the steps solved so far. COMSOL saves it when a run fails or is
  stopped, but not after `--kill`. `comsolq fetch J141 model --to DIR` copies it. For tables and pictures
  from it, submit a small script of kind `images` with `//RUN in DIR/partial.mph`. It loads the model
  with `ModelUtil.load("Model", "./partial.mph")` and then does the same as the end of the example.
- **After a solver failure leave out the last value in `partial.mph`.** It is the one that did not
  converge. In a test it was -2,000,000,000,000 where the others were between 0.3 and 1.

## Waiting longer than expected

`comsolq show ID` says what a job waits for:

| Reason | What to do |
|---|---|
| Measuring the mesh | Wait for the first size reading. [COMSOL can already be solving](memory.md#ask-the-runner) when the reading arrives. |
| `Waiting for memory on Windows.` | Wait for enough memory to be free. The [booking](memory.md) can change as the solver runs. |
| `Waiting for J141 to stop.` | A Cutoff needs resources that are still in use. Wait for the stop to finish. |
| `Restarts after J146.` | A [Cutoff](commands.md#priorities) interrupted the run. Wait on the same job number. Its next attempt starts from scratch. |
| Frozen because memory is low | Wait for enough memory to be free. A frozen run keeps what it has solved. |
| `Paused by the runner: the first runs of this batch failed for the same reason.` | [A question to you](#questions-to-you). You may answer it before you are asked. |
| `Paused by ...` anyone else | Someone holds it back. If it was not you, ask before you use `comsolq resume`. |
| `Waiting for the GPU on Windows.` | Wait, or preview a CPU run with `comsolq set J146 --gpu off --dry-run`. |
| `Waiting for cores on Windows.` | Wait, or preview a smaller request with `comsolq set J146 --cores 8 --dry-run`. |
| `The core limit on Mac is 12.`, `The memory limit on Windows is 52 GB.` | The request exceeds the limit even on an idle computer. Check the requested, allowed and currently available values with `comsolq show J146`. If suitable, preview `comsolq set J146 --cores auto --memory auto --dry-run`. |
| `The queue is paused.`, `Mac takes no new jobs.` | Do not resume it yourself. Check `comsolq machine` for the reason. |
| `Too little free disk on Mac.` | Tell the owner, and offer to [clean up](commands.md#clean). |
| `Mac is offline.` | Wait for the link to return. Use `comsolq set J146 --machine auto` only if all eligible computers are approved. |

## Saving files from a helper

Run `comsolq show ID` for a single run to see its last 20 events. If you see
`cannot save the helper's files`, the queue retries automatically after 1 second, doubling
the delay up to 60 seconds. Give the owner the full message so they can check free space,
file ownership and any conflicting file on the queue computer. Keep both copies intact.
Do not edit the files by hand or start the run again.

## The runner itself

Exit code 5 means that the engine cannot be reached. Running COMSOL jobs go on without it. The answer says why:

| Answer | What to do |
|---|---|
| `This command runs as another Windows user.` | Check the account and [sandbox access](README.md#for-the-owner) with the owner. |
| No connection to the queue | On a helper this can mean the link is down. Ask the owner to check `comsolq machine` on the queue computer and `comsolq engine log` on both. An accepted job may still be running. Check its number before repeating a change. |
| `The owner has stopped the engine.` | Ask before you start it. |
| `The engine does not answer.` | `comsolq engine start`. If it ends again: `comsolq engine log`, and tell the owner. |

Do not start COMSOL by hand meanwhile, unless the owner agrees.

After three different scripts have failed in a row on one computer, that computer takes no new jobs. The
cause is then probably COMSOL or its licence, not your script. Tell the owner.
