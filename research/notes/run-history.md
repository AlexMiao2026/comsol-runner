# What the recorded runs say

Numbers the design depends on, with the test each one comes from. Read on 2026-12-22 on the Windows
machine. The recorded runs belong to the owner's research projects and are not published.

## Progress, memory and saving

`py -3 research/measure_history.py` prints this section. It reads every COMSOL batch log of the projects
in about 3 seconds.

Largest gap between the shown progress and the real share of run time, in percentage points:

| Logs of at least 30 s | Method | Median | 9 of 10 logs within |
|---|---|---:|---:|
| 142 with at least 4 parameter steps | **count the steps** | **2** | **5** |
| | COMSOL's percent | 38 | 64 |
| 55 with at least 4 solver blocks instead | **count the blocks** | **5** | **20** |
| | COMSOL's percent | 3 | 96 |
| 21 with fewer of both | nothing to count | | |
| 142 whose setup ran more than once | **compare with the other runs** | **1** | **6** |
| | COMSOL's percent | 37 | 64 |

COMSOL's percent fell back at least once in 74 of 218 logs, so the runner does not use it, with
the exception below. The test assumes the total number of steps is known, so a job has to state it.

**Load ramps.** When one solve goes through many load values, the log says
`Continuation parameter load = ...`. Counting these lines is wrong, because the solver goes back and
adds values of its own: one recorded ramp got stuck at 69 % and had printed 58 lines by then. Here
COMSOL's percent is right. It rises by one share per given value and never fell back in the 34
recorded ramps, nor in the 6 recorded time-dependent solves. In a test with 21 load values it was at
most 16 points away from the real share of time. The headings of solver blocks wrap at 80 characters, so a block may end on a line without `>`.

Time left, shown as a range:

| Known | Range | Contained the real time left |
|---|---|---|
| at least 2 finished steps | 10 % of the time left, at least one step | at 290 of 307 moments |
| only earlier runs of the setup | 13 % of the usual run time | in 127 of 142 logs |

Memory:

| Case | Booking | Enough in |
|---|---|---|
| the same setup ran before | 1.3 times its highest earlier peak | 147 of 148 logs |
| a model that never ran | 16 GB | 70 of 80 models |
| | 1.3 times an [estimate](memory.md#the-estimate) from its number of unknowns | 75 of 80 models |
| | the same, corrected [after its first solve](memory.md#after-the-first-solve) | **73 of 77 models**, with a quarter less booked |

- The highest peak was 31.1 GB. 9 of 10 logs stayed within 15.6 GB.
- The number of unknowns alone does not predict memory: 2 to 154 GB per million in models of 50,000
  or more.
- GPU and CPU solves of one model must be kept apart. The 632,040-unknown model peaked at
  4.7 GB with the GPU and 9.8 GB without.

Saving a model: 322 recorded saves, 9 of 10 took at most 1 second, the longest 6. In runs of at
least 30 seconds this was 0.2 % of the time or less for 9 of 10. So the runner can let COMSOL save
every solved model and delete the ones nobody wants.

Run time of 243 logs: 154 under 2 minutes, 71 of 2 to 10 minutes, 17 of 10 to 60 minutes, 1 longer.

## Warnings

`py -3 research/measure_alarms.py` prints this section. A warning must stay silent in good runs.

| Rule | Good runs | Bad runs |
|---|---|---|
| idle for 5 minutes | in 49 recordings with a sample every 15 s, COMSOL was never idle for a whole sample | none recorded |
| 1.5 times slower than the slowest earlier run | silent in 140 of 142 | the other 2 really took 3.1 and 3.5 times as long |
| one solve reaches iteration 15 of 25 | silent in 175 of 181 | rang in all 3, at 51 to 64 % of the log |

## Recorded failures

45 error blocks in these logs, counted by their text:

| Cause | Number |
|---|---:|
| a check in the script itself, mostly mesh or geometry quality | 21 |
| a class missing or not loadable, often an inner class | 7 |
| unknown property, operation or feature | 5 |
| file or setting refused by COMSOL's security settings | 3 |
| empty selection | 3 |
| the solver did not converge | 3 |
| COMSOL could not build the geometry or the mesh | 2 |
| the model file could not be saved | 1 |

Missing classes and refused files, 10 of the 45, are what `submit` now prevents or finds
beforehand ([list](../../docs/agents/script.md#what-submit-checks)).

## Speed of the two machines

| Work | Windows | Mac |
|---|---|---|
| one frequency, about 630,000 unknowns | 7.9 s (GPU, 16 cores), 12.3 s (8 cores) | 9.0 s (12 cores), 7.7 s (15 cores) |
| one eigenvalue study, 24,000 unknowns | not measured | 45.5 s (4 cores), 42.8 s (8 cores) |

- An eigenvalue job gets 4 cores. Twice as many save 6 %.
- Four small eigenvalue jobs side by side, 3 cores each, finished 2.31 times sooner than one
  after the other on 12 cores (earlier Mac). On Windows three jobs of 8 cores beat one of 24.
- A frequency sweep takes time in proportion to its number of frequencies, so counting works.

Source: the owner's own speed tests. The seconds per frequency are the solver times in the logs divided by the number of frequencies.

## Disturbed runs

67 of 122 recorded test runs are marked as disturbed: other programs used 2 to 5.5 cores at the time.
All of them ran on an earlier Mac. The runner checks the load before it starts a job.

## How COMSOL behaves in batch

Small test jobs with COMSOL 6.4 (build 429) on Windows, 2026-12-22:

| Question | Result |
|---|---|
| Can parameters be passed? | Yes. Words after `-inputfile X.class` arrive in `main(String[] args)`. Without any, `args` is `null`, not an empty list. |
| Can a job be stopped and keep its results? | Yes, by writing the single line `Stop 100` into `out.mph.status`, as documented. It took 3 s in a small model and 29 s in the first step of one with 668,000 unknowns. The solved steps are saved as `.mph`; exports after the solve do not run. |
| What is left when a run fails? | COMSOL saves the model as `out_Model.mph`, although the script ended with an exception. A ramp that failed at its fourth load value held the three solved ones, and a last one that had not converged: -2e12 where the others were 1 to 0.3. |
| When is the solved model saved? | At the end of every run, as `out_Model.mph`, unless the script removes its model or COMSOL gets `-nosave`. With `-nosave` a failed run leaves no model at all. |
| Can a model file be run with other values? | Yes, by a small script that sets its parameters ([RunModel.java](../../backend/engine/src/runs/RunModel.java)). A saved model of the example, changed to 50 mm and a finer mesh, gave the same table as the script with these values, to every digit. COMSOL's own options `-pname` and `-plist` are no way: in earlier tests they failed when the model already sweeps that parameter. |
| What can be read from a model file before it runs? | Its parameters, studies, tables and exports, in 16 to 21 s. COMSOL also turns `range(50,10,60)` into numbers, so the steps can be counted: 6 were announced for a sweep of 2 lengths and 3 frequencies, and the log had 6. |
| Where do the exports of a model file go? | To the full paths stored in it. After replacing the folder by `./` a picture, a data file, an animation and a table all arrived in the job's folder. |
| Can a model file use the GPU? | Yes, if its solvers are set to cuDSS. Changed to MUMPS it ran on the processor, with the same results to 10 digits. |
| Can it be killed? | Yes, in 0.7 s with `taskkill /T /F`. Nothing is kept. |
| Does the exit code show success? | No. It is 0 after success, stop and cancel. |
| Can jobs run side by side? | Yes, 4 sessions at once, each with its own `-prefsdir`, `-tmpdir` and `-recoverydir`. |
| Can the script read its environment? | No, COMSOL's security settings refuse it. |
| Can it write files with Java? | Refused by default. With `-Dcs.filepermission=full` for that one start it works, but only with plain relative names. |
| Do COMSOL's own files work with relative names? | Yes, when they start with `./`: table, picture, animation, data, plot data, geometry and model, for writing; table, geometry and model for reading. A picture of a new model without `./` ends with `Failed to create directory`. |
| How long does compiling take? | 4 s per file, about 20 s the first time. A helper class is compiled first, and both calls need `-classpathadd` with the full folder path. |
| What does a mistake in the parameters look like? | The script's exception text is in the batch log after 1 s: `Error running java class.`, `Unknown parameter: hmx=3[mm]`. |
| Does the GPU switch work from a script? | Yes. The log then has `GPU device 0:` and `Using cuDSS.`. Results of the example agree with the processor to 8 digits. |
| Does a job survive a closed SSH session? | On Windows only when it was not started by that session. On the Mac with `nohup`. |

`-np` also changes the saved COMSOL preference for cores unless the job has its own
`-prefsdir`.

## Windows engine restart

In the [isolated check](../../docs/testing.md#windows-engine-restart), Task Scheduler started the
engine twice. One TipSweep ran on two CPU cores with `hmax=1[mm]`. The first engine exited at
100 Hz. The second found the same process ID, creation time and Windows job at 100 Hz, then saw
400 Hz. COMSOL exited with code zero. One launch produced one `ALL DONE` and two nonempty files,
`tip.csv` and `field.png`. No probe processes, task or temporary folder remained.

## Not tested yet

- Passing parameters and stopping gently on the Mac.
- Both machines solving at the same time.
- Continuing a stopped sweep with `-recover` or `-continue`.
- The same handoff on the Mac, or recovery after a forced engine crash.
