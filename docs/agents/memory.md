# How much memory does a model need?

You rarely have to know. For a new model the runner books 16 GB, or its own estimate as soon as the mesh is
built. Later bookings use the highest comparable working-set peak plus 30%, rounded up to
whole GiB. For example, a stable 1.4 GiB peak needs 2 GiB. Windows Commit is a separate
system reading. It does not count toward the machine booking budget.

A job above its RAM booking gets a warning in the job view and inbox. Use the recorded peak to
adjust later bookings. The current booking stays in place.

In Settings each computer has its own scheduling budget. For example, jobs booked at
8 and 12 GB together reserve 20 GB, even if they use 9 and 6 GB. Only the first job gets a warning.
A frozen or stopping job keeps its reservation until exit. Mesh probes also reserve 4 GB each.

Drag or type a whole number up to 1.5 times installed RAM. The dashed extension is extra
booking capacity. The three marks use the physical portion as their scale. For example, a 70 GB budget on a 64 GB machine can admit
two 35 GB bookings. This assumes staggered peaks and risks paging or allocation failure.

By default, system RAM use above 90% holds new starts. Above 95% the runner can freeze one job
that is over its own RAM booking. Above 97% it can stop such an attempt. Equality stays in the
lower band. A frozen run resumes when the pressure or overrun clears. Adjust these percentages
per computer in Settings or with [machine](commands.md#machine).

Windows Commit can delay mesh probes or a retry after a failed allocation. Ordinary solves have no runner-imposed Commit cap.
An allocation can still fail between readings. Check the job log and the Windows Commit peak.

## What decides it

| | Effect |
|---|---|
| **Number of unknowns**, the values COMSOL solves for at once (degrees of freedom) | With twice the unknowns a compact part needs up to 2.5 times the memory, a thin one up to 2 times. |
| **Shape** | A compact 3D part needs up to three times as much as a thin one, a 2D model the least. |
| **Kind of study** | A frequency sweep needs up to 1.8 times as much as a single solve. |
| **GPU** | Less than half the RAM for a large sweep. But Windows has to reserve about as much again as is used on the card. The runner counts that too. |
| Many frequencies | Little on Windows: 40 frequencies took 7 % more memory than a single one, 10 in a larger model 14 %. On the Mac one long series grew from 4 to 15 GB. |
| Cores | Little: 2.7 GB on 4 to 8 cores, 3.3 on 32, for the same model. |

**The number of mesh elements is not enough.** One element makes 4 to 6 unknowns in the solid
models of the table and made 12 in another one. The size reading in the COMSOL log can arrive after solving starts.

## Table

GB of RAM at the highest point. Measured on 2026-12-22 on the Windows machine: a steel part, quadratic
elements, direct solver, 4 cores. Values with "about" lie beyond the largest measured case and are calculated.

| Sweep (`sweep`) with | Compact part | Thin part | 2D cross-section |
|---|---:|---:|---:|
| 50,000 unknowns | 1.9 | 1.4 | 1.0 |
| 100,000 | 2.9 | 2.0 | 1.2 |
| 250,000 | 7.5 | 3.7 | 1.7 |
| 500,000 | 17.5 | 6.9 | about 2.5 |
| 1,000,000 | about 43 | about 14 | about 4.0 |

| Single solve (`load`) with | Compact part | Thin part | 2D cross-section |
|---|---:|---:|---:|
| 50,000 unknowns | 1.5 | 1.3 | 0.9 |
| 100,000 | 2.1 | 1.7 | 1.0 |
| 250,000 | 4.6 | 2.7 | 1.3 |
| 500,000 | 10 | 4.8 | about 1.8 |
| 1,000,000 | about 24 | about 9.4 | about 2.5 |

| Eigenfrequencies (`eigen`) with | Compact part | Thin part | 2D cross-section |
|---|---:|---:|---:|
| 50,000 unknowns | 1.5 | 1.3 | 0.9 |
| 100,000 | 2.3 | 1.7 | 1.1 |
| 250,000 | 5.4 | 2.6 | 1.4 |
| 500,000 | 12 | 4.4 | about 2.0 |
| 1,000,000 | about 30 | about 8.4 | about 2.8 |

These are estimates. Take the row with the next larger number of unknowns and the column with the most
similar shape, and add 30 %. Two real models for comparison, both thin: a frequency sweep with 632,040
unknowns needed 10.3 GB, the finer one with 1,304,421 needed 21.1 GB.

## Ask the runner

```text
comsolq measure --unknowns 500000 --kind sweep
comsolq measure TipSweep.java "length=60[mm]" --json
```

The first command estimates memory from standard cases without starting COMSOL.
The second checks a script or model. It can reuse matching CPU history. A fresh measurement
needs two free CPU cores and 4 GB for up to ten minutes. Windows enforces the memory cap.
If the computer is busy, retry when it has room.

**A fresh measurement can do solver work.** The runner stops at the first size reading it sees.
COMSOL can buffer the log. A Windows test reported 3,813 unknowns and 582 elements after
about 17 seconds of measurement. An iteration had already run and the next frequency had started.
For a fresh measurement, `solverWorkSeen` in JSON says whether the log showed solver activity.
A false value cannot rule it out. Use the first command when you only need an estimate.

## When to set it yourself

| Line | Use it when |
|---|---|
| `//RUN memory 24` in the script | You know that it needs more than its first solve shows, because a large study follows a small one. It is a minimum. |
| `--memory 24` | You repeat a measurement and need the same booking. The runner books exactly this, unless measured RAM or a script minimum requires more. |

Do not book more "to be safe". What you book and do not use keeps other jobs waiting.

## When the estimate was wrong

Check the attempts with `comsolq show ID` if a run takes longer than expected.

| When | What happens |
|---|---|
| RAM use exceeds the job booking | The warning shows the observed RAM and budget. |
| both RAM thresholds are exceeded | Freeze can pause the run. Stop can end the attempt and retry if the observed requirement fits. |
| it ends with `Out of memory` | A Python allocation failure with a measured Commit peak can retry with more Commit headroom. A general allocation failure can retry with 1.5 times the RAM. Both use the [job retry limit](commands.md#retries). If the retry fails, inspect the log. |

## Too large for every computer

The failure gives the observed physical RAM and the largest configured limit. Check
the actual metric before changing the model. Ways to lower RAM use include the following.

1. **Symmetry.** Half of the part has half the unknowns and needs less than half the memory.
2. **A coarser mesh** where little happens. Compare one result with a finer mesh before you trust it.
3. **2D** or axial symmetry, if the part allows it.
4. **The disk.** The solver can keep most of its numbers there. On every direct solver, set `ooc` = `on`,
   `incore` = `manual` and `oocmemory` = `3000`, its share of the RAM in MB. `useGpu` in the
   [example](TipSweep.java) shows how to reach them all. In a test the model took 5.6 GB instead of 9.9
   and 2.2 times as long, with the same result.
5. **An iterative solver.** It needs much less, but may not converge. Try it on a small model first.
6. **More memory for COMSOL.** The limit belongs to the owner, so ask.

Then submit the changed model.

**Even larger, and yet it runs.** A model that needs more than all the RAM of a computer, such as 70 GB on
Windows, does not ask for that much: COMSOL moves the numbers of its solver to the disk by itself. What it
asks for then may fit. The job goes on slowly, with a [warning](problems.md#warnings-while-a-job-runs).
