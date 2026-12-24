# Memory: what models need, and how to stay within it

Tests of 2026-12-22 on the Windows machine (64 GB RAM, RTX 4090, COMSOL 6.4 build 429). The rules made
from them are in the [design](../../plan/design.md#memory). Nothing was run on the Mac.

## Is the mesh enough to know the memory?

Only roughly. What counts is the number of **unknowns**: the values COMSOL solves for at once. COMSOL calls
them degrees of freedom. They follow from the mesh, the element order and the physics:

| Model | Elements | Unknowns | Unknowns per element |
|---|---:|---:|---:|
| standard cube | 134,719 | 555,960 | 4.1 |
| standard plate | 139,430 | 676,611 | 4.9 |
| standard plate, coarse | 6,858 | 41,319 | 6.0 |
| standard 2D cross-section | 100,920 | 405,282 | 4.0 |
| real thin part | 144,716 | 632,040 | 4.4 |
| another recorded model | 59,660 | 712,498 | 11.9 |

The number of unknowns alone is not enough: the recorded models of 50,000 or more needed 2 to 154 GB per
million unknowns. Kind of study, shape and solver make the difference. So comparing with other models only
gives an [estimate](#the-estimate). The right number comes from [the solver](#the-solver-knows-it).

**The model has to be meshed, but not solved.** COMSOL writes
`Number of degrees of freedom solved for: 632040` when the mesh is built and before the first solve. In
132 recorded runs of models over 200,000 unknowns this line came after 7 s (median), in 9 of 10 within
21 s, at the latest after 232 s. COMSOL had used 1.6 GB by then, 3.0 GB at most.

A test run was ended at this line: 285,840 unknowns were known after 27 s with 1.2 GB, instead of
8.7 GB and 110 s for the whole run. The script needed no change.

## The solver knows it

A direct solver first plans its work. After that it knows how much memory it needs. The solvers tell
this number to the program that calls them
([PARDISO](https://www.intel.com/content/www/us/en/docs/onemkl/developer-reference-c/2026-0/pardiso-iparm-parameter.html),
[MUMPS](https://mumps-solver.org/doc/userguide_5.9.2.pdf),
[cuDSS](https://docs.nvidia.com/cuda/cudss/latest/types.html)), but COMSOL does not pass it on. It can be
seen from outside: the solver has Windows [reserve](#ram-and-reserved-memory) all of it at once, and fills
it only afterwards.

`py -3 research/memory_request.py` looks at runs four times a second and tries this rule: **the solver has
asked when a run reserves more within one second than all the RAM it has in use.** It counts once the
number of unknowns is known, and from 3 GB on. One second later the number is read. Windows, 8 cores:

| Model | Unknowns | Known after | Asked after | RAM in use then | Asked for | RAM in the end | Reserved in the end | Times as much |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| cube, eigenfrequencies | 121,245 | 30 s | not seen | | | 2.6 | 3.2 | |
| plate, eigenfrequencies | 282,924 | 33 s | not seen | | | 2.8 | 3.3 | |
| plate, single solve | 282,924 | 33 s | not seen | | | 3.0 | 3.4 | |
| cube, sweep | 121,245 | 32 s | 36 s | 1.9 | 4.2 | 3.4 | 3.8 | 0.90 |
| plate, sweep | 282,924 | 35 s | 42 s | 2.1 | 5.0 | 4.0 | 4.6 | 0.94 |
| cube, single solve | 285,840 | 30 s | 37 s | 2.4 | 6.3 | 5.3 | 5.8 | 0.92 |
| cube, sweep, GPU | 121,245 | 22 s | 24 s | 1.6 | 6.6 | 1.6 | 6.4 | 0.96 |
| plate, eigenfrequencies | 676,611 | 31 s | 55 s | 3.1 | 6.5 | 5.8 | 6.9 | 1.05 |
| cube, eigenfrequencies | 285,840 | 31 s | 39 s | 1.9 | 5.5 | 6.2 | 7.1 | 1.29 |
| plate, single solve | 676,611 | 30 s | not seen | | | 6.4 | 7.3 | |
| plate, sweep, GPU | 282,924 | 25 s | 29 s | 1.6 | 7.4 | 2.6 | 7.5 | 1.02 |
| cube, sweep | 285,840 | 23 s | 30 s | 2.8 | 10.0 | 8.7 | 9.6 | 0.96 |
| plate, sweep | 676,611 | 29 s | 44 s | 4.0 | 11.0 | 9.4 | 10.6 | 0.96 |
| real thin part, coarse mesh | 632,040 | 43 s | 56 s | 4.0 | 9.6 | 9.8 | 10.8 | 1.13 |
| cube, single solve | 555,960 | 23 s | 33 s | 3.4 | 12.7 | 11.4 | 12.4 | 0.97 |
| cube, eigenfrequencies | 555,960 | 26 s | 39 s | 3.3 | 11.0 | 14.2 | 15.9 | 1.44 |
| cube, sweep, GPU | 285,840 | 25 s | 29 s | 1.7 | 16.1 | 2.1 | 16.1 | 1.00 |
| plate, sweep, GPU | 676,611 | 29 s | 40 s | 2.2 | 16.0 | 3.8 | 16.1 | 1.00 |
| cube, sweep | 555,960 | 24 s | 36 s | 3.9 | 21.6 | 20.0 | 21.5 | 1.00 |
| real thin part, full mesh | 1,303,659 | 44 s | 72 s | 6.7 | 20.1 | 21.1 | 22.8 | 1.13 |

- **Seen in 16 of 20.** Three of the others needed less than 4 GB. The fourth is a thin part with 7.3 GB,
  whose reserved memory rose by only 0.9 times the RAM in use.
- **1.3 times the number was enough in 15 of the 16.** The solver of the large cube for eigenfrequencies
  asked again ten seconds later. In a second run it asked for 13.5 GB and needed 16.6. That is why the
  booking is checked again [after the first solve](#after-the-first-solve).
- **The rule is clear.** Before the request, reserved memory never rose by more than 0.88 times the RAM in
  use within a second. At the request it was 1.25 to 7.5 times.
- An earlier rule, *twice as much reserved as in use*, gave a false alarm: RAM fell from 3.4 to 2.2 GB
  while 5.3 GB stayed reserved. The real request, 10.4 GB, came 3.6 s later. It also overlooked small models.
- Why wait one second: with the GPU 10.5 GB were reserved at first and 15.9 half a second later.
- MUMPS on Windows asked for 9.3 GB, and ten seconds later for 13.2.

**The real thin part** is a model from the owner's work, for a frequency sweep. It is not published, so the
script runs only the other 18. With the full mesh its solver asked for 20.1 GB after 72 s, with 6.7 GB in
use. A complete run took 63 minutes and needed 21.1 GB of RAM and 22.8 reserved. The estimate from its coarser mesh books 29 GB, the standard cube 79. By that number alone
the model would have been refused.

**If the number does not fit:** `--room 6 cube-sweep-16` plays a computer with 6 GB free. The solver asked
for 9.8 GB, the run was ended after 31 s, and its second start with 12.7 GB was enough (10.0 reserved).

### When the computer has too little RAM

COMSOL's default lets the solver work on the disk when its factors need more than 99 % of the RAM. The log
then says `Information: PARDISO is switching to out-of-core mode.`, or the same with `MUMPS`. All the RAM
counts, not what is free: with the limit set to 15 % (9.6 GB), a model with about 8 GB of factors stayed in
the RAM, although only 24 GB were free.

The cube for a sweep with 285,840 unknowns on 8 cores, each run alone:

| Factors | Solve | RAM | Reserved |
|---|---:|---:|---:|
| in the RAM | 50 s | 8.8 | 9.9 |
| on the disk, switched by COMSOL (limit set to 10 %) | 244 s | 9.0 | 9.7 |
| on the disk, chosen by the script: `ooc` `on`, `incore` `manual`, `oocmemory` `3000` | 109 s | 5.0 | 5.6 |

- The three results agree in 13 digits. More than 6.5 GB lay on the disk.
- The switched solver saved nothing here, because the model would have fitted. One of the 243 recorded logs
  shows a real case: eigenfrequencies on a Mac with 36 GB, 3,283,086 unknowns. The run took 13.6 GB and ended
  well after 27 minutes. So a run on the disk goes on, with a warning.
- A script that chooses the disk itself prints no such line. Its request was not seen (0.85 times the RAM in
  use), so the first solve gives the number.

## After the first solve

When the first solve is over, the run has filled what its solver asked for.
`py -3 research/measure_history.py` takes this moment from the 77 recorded models that have a first solve in
their log. They needed 489 GB together:

| Booked | Enough in | GB together |
|---|---:|---:|
| the estimate, 1.3 times | 72 | 828 |
| after the first solve: on Windows 1.3 times the most reserved, on the Mac 1.7 times the most RAM | **73** | **611** |

- For models of 5 GB or more the first step was over after 19 s (median), in 9 of 10 within 46 s.
- Reserved memory times 1.3 was enough in 33 of 35 models on Windows.
- **Refusing by an estimate is wrong.** Of the models that ran to their end, the standard cube would have
  refused 7 on both computers, the estimate 2, the number after the first solve none.

Too small were:

| Needed | Booked | Run |
|---:|---:|---|
| 18.5 | 18 | eigenfrequencies on the Mac, 1,443,528 unknowns |
| 16.7 | 5 | sweep with the GPU, 809,154 unknowns |
| 15.4 | 8 | eigenfrequencies on the Mac, 100,023 unknowns, after hundreds of solves |
| 4.4 | 3 | bands on Windows, 100,023 unknowns |

## On the Mac

Nothing was run there, only old logs were read. The Mac does not count reserved memory for a group of
programs. The second pair of numbers in COMSOL's `Memory:` line is the address space of its process. During the
first factorization it grows by about what the model needs in the end (0.75 to 1.19 times in most of 94
logs), but in two steps, at the first line of the factorization only by a fifth.

| Booked after the first solve, 42 models | Enough in | GB together |
|---|---:|---:|
| 1.7 times the most RAM | 40 | 408 |
| 1.3 times the RAM before and the growth of the address space | 37 | 454 |

So the runner takes the RAM. Whether the address space tells the number while the solver runs has to be tried
on the Mac (M3 in the [roadmap](../../plan/roadmap.md)).

## Standard cases

[`MemoryCases.java`](../../backend/engine/src/memory/MemoryCases.java) builds a steel part of a chosen shape, mesh and
study. `py -3 research/memory_cases.py` runs the 32 cases and writes
[`memory-cases.csv`](../../backend/engine/src/memory/memory-cases.csv). They take 32 minutes of COMSOL time together,
several side by side, each with 4 cores.

GB of RAM at the highest point, read from the curve through the measured sizes:

| Unknowns | Sweep: cube | plate | 2D | Single solve: cube | plate | 2D | Eigen: cube | plate | 2D |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 50,000 | 1.9 | 1.4 | 1.0 | 1.5 | 1.3 | 0.9 | 1.5 | 1.3 | 0.9 |
| 100,000 | 2.9 | 2.0 | 1.2 | 2.1 | 1.7 | 1.0 | 2.3 | 1.7 | 1.1 |
| 250,000 | 7.5 | 3.7 | 1.7 | 4.6 | 2.7 | 1.3 | 5.4 | 2.6 | 1.4 |
| 500,000 | 17.5 | 6.9 | 2.5 | 10 | 4.8 | 1.8 | 12 | 4.4 | 2.0 |
| 1,000,000 | 43 | 14 | 4.0 | 24 | 9.4 | 2.5 | 30 | 8.4 | 2.8 |

The largest measured cases had 555,960 (cube), 676,611 (plate) and 405,282 (2D) unknowns. What lies
above is continued from there.

- **A compact 3D part needs the most,** up to three times as much as a thin one. So the cube is the estimate
  for a model about which nothing else is known.
- The owner's recorded models, most of them thin, lie close to the line of the plate.
- These sweeps have one frequency. More of them need little more on Windows, and only during the first
  few: the cube with 35,718 unknowns took 1.5 GB for one and 1.7 for 40, with 121,245 unknowns 3.4 for
  one and 3.8 for 10. The factor 1.3 covers that.
- The number of cores matters little on Windows: a model with 75,519 unknowns took 2.4 GB on 1 core,
  2.7 on 4 to 8 and 3.3 on 32. On the Mac one model took 10 GB on 1 core and 15 on 2 or more.

## With the GPU

| Sweep | Unknowns | RAM without | RAM with | Reserved without | Reserved with | On the card |
|---|---:|---:|---:|---:|---:|---:|
| cube | 121,245 | 3.4 | 1.6 | 3.8 | 6.4 | 4.4 |
| cube | 285,840 | 8.7 | 2.1 | 9.6 | 16.1 | 14.1 |
| plate | 282,924 | 4.0 | 2.6 | 4.6 | 7.5 | 5.0 |
| plate | 676,611 | 9.4 | 3.8 | 10.6 | 16.1 | 13.5 |

- The GPU saves RAM, but Windows has to reserve about as much again as is used on the card. COMSOL's
  own log does not show this. The job object of the run does.
- With 20 GB free on the card, thin parts fit up to about 900,000 unknowns (809,154 fitted, 1,304,421
  did not), compact ones only up to about 370,000.

## RAM and reserved memory

Windows reserves memory when a program asks for it, before it is used. RAM and page files together
are the limit: 76.7 GB here, of 63.7 GB RAM. When it is reached, a request is refused and COMSOL ends with
`Out of memory`, although RAM may be free.

- **On this PC the reserved memory runs out first.** At one moment 34.5 GB of RAM were free, but only
  29.1 GB could still be reserved.
- A factorization reserves in jumps: 2 GB within 0.25 s, while RAM follows over 12 to 27 s. Four runs
  that factorized at the same moment reserved 12 GB in 1.3 s. A look once per second comes too late
  for that, so every run needs a cap of its own.
- **Page files do not grow in time.** Both are managed by Windows, which
  [enlarges them](https://learn.microsoft.com/en-us/troubleshoot/windows-client/performance/introduction-to-the-page-file)
  when 90 % is reserved. In the test 91.6 % was reserved for 40 s and the limit did not move.

## What happens at the limit

| Test | Result |
|---|---|
| A run that needs 5.8 GB gets a cap of 3 GB | It ends cleanly with `Out of memory during LU factorization.` The other runs did not notice. |
| The cap of a running job is raised from 2 to 6 GB | It goes on and ends normally with 3.1 GB used. |
| A sweep is frozen for 1 minute in the middle of a solve, then goes on | Same result as without: 5.489525036640858E-5 and 5.489525036640928E-5 |
| The same for 10 minutes | 5.489525036640549E-5, the same in 13 digits |
| The engine ends and a new one wants to raise the cap (tried with a small program, not with COMSOL) | It finds the job object by its name only if the run itself holds a handle to it. Then the cap can be raised and the run ended. |

While a run was frozen it kept its memory, used no processor and wrote nothing to its log.

## The estimate

It puts the queue in order until the solver has asked. `py -3 research/measure_history.py` tests it on the
recorded runs:

| Case | Booked | Enough in |
|---|---|---:|
| the setup ran before | 1.3 times its highest peak | 147 of 148 logs |
| 80 models, each as if it were new | 16 GB for all, 1,280 GB together | 70 |
| the same 80 | from the unknowns, times 1.3, 852 GB together | **75** |

The 80 models needed 494 GB together. The rule takes the first that exists:

| Estimate from | How | Enough in |
|---|---|---:|
| the same script with another size | the nearest size, scaled | 52 of 56 |
| the same kind of study at a similar size, up to 1.5 times larger or smaller | the highest of them, scaled | 19 of 19 |
| the standard cases | the cube with the same number of unknowns | 4 of 5 |

*Scaled* means: of a run's peak, 0.7 GB is COMSOL itself. The rest grows with the number of unknowns to the
power of 1.2, and shrinks in proportion to it. Bookings are whole GB, at least 3.

The five that were too small:

| Needed | Booked | Run |
|---:|---:|---|
| 16.7 | 8 | sweep with the GPU, 809,154 unknowns |
| 15.4 | 15 | eigenfrequencies on the Mac, 100,023 unknowns, after hundreds of solves. The first took 4.2 |
| 7.0 | 4 | sweep on the Mac, 75,519 unknowns |
| 4.4 | 3 | bands on Windows, 100,023 unknowns |
| 3.3 | 3 | sweep on Windows, 75,519 unknowns |

No estimate is always right. That is why the solver's number replaces it, and why a run is also watched, may
be frozen, and has a cap.

## Other ways

| Way | What came out |
|---|---|
| COMSOL's [advice](https://www.comsol.com/blogs/much-memory-needed-solve-large-comsol-models/): solve two coarser meshes and continue the line | 8 to 32 % too low for the standard cases. For the owner's models 0.71 to 1.20 times the real value, once 2.57. It costs two more runs. |
| Learning from earlier tasks: [Ponder](https://arxiv.org/abs/2408.00047), [Sizey](https://arxiv.org/abs/2407.16353), [KS+](https://arxiv.org/html/2408.12290v1) | Made for the same task with other input. Does not help with a model that never ran. Not tested. |
| Asking the solver before it starts, as [Abaqus](https://ceae-server.colorado.edu/v2016/books/usb/pt01ch03s04aus32.html) and [Ansys](https://ansyshelp.ansys.com/public/views/secured/corp/v252/en/ans_per/perlineqsolv.html) offer it | COMSOL has nothing like it. Reading the request from outside is the closest to it. |

## Not tested

- The standard cases on the Mac, freezing COMSOL there, and reading there what a solver asks for.
- A model on Windows that really needs more than the RAM.
- A frozen run whose GPU memory another program wants.
- Models that solve a small study first and a large one later. The runner reads every new number of
  unknowns, so it should notice.
