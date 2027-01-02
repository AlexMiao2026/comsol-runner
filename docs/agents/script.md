# Scripts and model files for the runner

For Python, see the [Python job guide](python.md). For COMSOL, use Java or a
[finished model file](#a-model-file-instead-of-a-script).

A script is one COMSOL Java file. It reads its parameters from the command line, prints three
lines, and writes its results into the folder it is started in. [TipSweep.java](TipSweep.java) is a
complete example: copy it. It was run on 2026-12-22 with COMSOL 6.4 on Windows, on the processor in
28 seconds and on the GPU in 30. The results agree to 8 digits. See [local queue checks](../testing.md) for later tests.
Real Mac and cross-computer solves still need verification.

## Comment lines above the class

| Line | Meaning |
|---|---|
| `//RUN kind sweep` | Needed. `sweep`: frequencies or parameter values, solved one by one. `eigen`: eigenvalues. `load`: any other solve, that is a single one, a nonlinear one, a load ramp, or a time-dependent one. `images`: tables and pictures from a solved model. It decides how many cores the job gets, and how its memory is estimated. |
| `//RUN out tip.csv field.png` | Needed. Every file the job must deliver. The job fails if one is missing, empty, a table without numbers or a blank picture. Patterns are allowed: `mode-*.png` needs at least one match. |
| `//RUN in ../shared/plate.mphbin` | Files the script reads, as seen from the script. They appear in the job's folder under their plain name: `./plate.mphbin`. A helper class is an input too: `//RUN in Names.java`. |
| `//RUN gpu ok` | The script can use [the GPU](#the-gpu). Worth it for large sweeps only. |
| `//RUN memory 24` | The least GB to book. Usually not needed: a new model gets what its solver asks for, later runs get what it really used. Use it when a large study follows a small one ([more](memory.md#when-to-set-it-yourself)). |
| `//RUN java-io` | The script writes or reads [files with Java](#files). |

## Printed lines

| Line | When | Used for | Without it |
|---|---|---|---|
| `[config] {length=60[mm], hmax=3[mm]}` | before anything is solved | shows which values were really used. Each given parameter must appear in it. | `submit` refuses the script |
| `[steps] 98` | before the first solve | percentage and time left | an estimate from earlier runs, or only the running time |
| `[elements] 582` | after the mesh is built | shown beside the number of unknowns, which COMSOL prints itself | only the unknowns are shown |
| `[percent] 40` | after each round of your own loop | replaces `[steps]` when their number is not known, for example in an optimisation | |
| `ALL DONE` | as your last line | the sign of success. `ALL DONE GPU` counts as well. | the job fails, even if COMSOL reports success |

What a step is depends on the kind. The runner counts them in COMSOL's log.

| Kind | One step is |
|---|---|
| `sweep` | one frequency or parameter value. Two cases with 49 frequencies are 98. |
| `eigen` | one solve, however many modes it finds |
| `load` | one solve, however many load values or time steps it goes through. A ramp with 30 load values is 1. The runner follows COMSOL's own percentage in it, because COMSOL adds values of its own. |
| `images` | one picture |

If your own check fails, throw an exception with a full sentence. It becomes the reason that the
the queue and `comsolq wait` show:

```java
if (quality < 0.04) throw new IllegalStateException("Mesh quality " + quality + " is below 0.04.");
```

## Parameters

- They arrive as `name=value` in `args`. Give every one a default, and refuse unknown names, as the
  example does. A mistyped name would otherwise run with the default and look right.
- Without any parameter `args` is `null`, not an empty list. The example is prepared for that.
- `System.getenv` and `System.getProperty` do not work: COMSOL refuses them.

## Files

Start every file name with `./`. The job has a folder of its own, so names never collide, not even
between the runs of a batch. All of these were tried out:

| Write | |
|---|---|
| table | `model.result().table("tbl1").save("./tip.csv")` |
| picture | `model.result().export("img1").set("pngfilename", "./field.png")` |
| animation | `model.result().export("anim1").set("giffilename", "./modes.gif")` |
| data, plot data | `model.result().export("data1").set("filename", "./data.txt")` |
| geometry | `model.component("comp1").geom("geom1").exportFinal("./part.mphbin")` |
| solved model | nothing: submit with `--keep-model` |

| Read | |
|---|---|
| table of values | `model.func("int1").set("filename", "./curve.txt")` |
| geometry | `model.component("comp1").geom("geom1").feature("imp1").set("filename", "./plate.mphbin")` |
| model | `ModelUtil.load("Model", "./solved.mph")` |

- Without `./`, COMSOL 6.4 could not write a picture of a model that was built in the script:
  `Failed to create directory`.
- Leave the model alone at the end. COMSOL then saves it, and the runner deletes it unless somebody
  asked for it, which is possible until the job ends. After `ModelUtil.remove("Model")` there would
  be nothing to keep.
- A file that is not listed under `//RUN out` is kept as well, but nobody checks it.
- Prefer COMSOL's own exports. It forbids file access from Java (`access denied`), unless the script
  says `//RUN java-io`. Even then only plain relative names work, not `getAbsolutePath()`.

## A model file instead of a script

A model built by hand can be handed in as it is: `comsolq submit plate.mph "gap=0.6[mm]"`. The
runner sets the parameters, solves the study, fills the tables and runs every export.

| In the model | For the job |
|---|---|
| parameters under Global Definitions | what you may set with `name=value` |
| study | chosen with `--study std1` when there are several. It decides the kind of job and the number of steps. |
| derived values, evaluation groups | tables named by their tags: `tbl1.csv`, `eg1.csv` |
| exports: picture, animation, data, table | files named as in the model. Its folders are ignored. |
| direct solvers set to cuDSS | the job may get the GPU |

- It can only deliver what the model has as a table or an export. A model with neither is refused.
- The model may be compact, without mesh and solution.
- Checks of your own, changes of the geometry beyond its parameters or several studies in one job
  need a script. It can load the model: `ModelUtil.load("Model", "./plate.mph")` with
  `//RUN in plate.mph`.
- Tried out on 2026-12-22 on Windows, with sweeps, both kinds of tables, a picture, a data file and
  an animation, on the processor and on the GPU. Not tried: models that read other files while they
  solve.

## Eigenfrequencies instead of a sweep

Only these parts of the example change. Tried out on a clamped steel plate of 1, 2 and 3 mm: the
first frequency was within 0.4 % of plate theory.

```java
//RUN kind eigen

System.out.println("[steps] 1");
model.study("std1").create("eig", "Eigenfrequency");
model.study("std1").feature("eig").set("neigs", 6);

// The table: one row per mode, frequency in Hz.
model.result().numerical().create("gev1", "EvalGlobal");
model.result().numerical("gev1").set("expr", new String[]{"freq"});
model.result().numerical("gev1").set("table", "tbl1");
model.result().numerical("gev1").setResult();

// The picture: which mode it shows.
model.result("pg1").set("looplevel", new int[]{1});
```

## The GPU

The runner decides whether a job gets the GPU. To a script with `//RUN gpu ok` it always passes
`gpu=on` or `gpu=off`. With `gpu=on` the script must choose the solver cuDSS on **every** direct
solver, also nested ones. The method `useGpu` in the example does that. Three settings belong
together:

| Setting | Why |
|---|---|
| `linsolver` = `cudss` | the solver that runs on the GPU |
| `cudssprecision` = `double` | models with very soft and very stiff parts need it |
| `cudsshybridmemory` = `never` | a model that does not fit then ends with an error; with the other values COMSOL 6.4 crashed |

It pays off for sweeps of large models: 1.6 times as fast at 630,000 unknowns. Thin parts of up to
about 900,000 unknowns fit into its memory, compact ones of up to about 370,000. A model that does not
fit is run again without it. An eigenvalue problem is factorised only once, and only that
part runs on the GPU, so expect little there. That was not measured.

## What COMSOL's compiler accepts

- Java 6 syntax: no `<>`, no lambdas, no `switch` on text, no `try (...)`, no `String.join`.
- `public static void main(String[] args)` in the class that has the name of the file. Add
  `throws Exception` when the script uses `ModelUtil.load` or `model.save`.
- Do not write `*/` inside a comment, because it ends the comment. Paths such as `runs/*/log`
  contain it.

## What `submit` checks

These mistakes are found in seconds. Without the check they show up when the job starts, or after
hours of solving when the results are written.

| Check | What happens otherwise |
|---|---|
| it compiles | COMSOL cannot start it |
| it has `main(String[] args)` | `Error loading java class` |
| `//RUN kind` and `//RUN out` are there, and it prints `[config]` and `ALL DONE` | nobody can tell whether it worked |
| input files exist, and no two have the same name | it stops when it reads them, or reads the wrong one |
| every given parameter name occurs in the script | the default is used silently |
| no `System.getenv` or `System.getProperty` | `access denied` |
| `java.io` and `java.nio` only with `//RUN java-io` | `access denied` |
| with `--keep-model`, the script does not remove its model | nothing is left to keep |
| a model file has the study and every given parameter, something to deliver, and no two exports with the same file name | it solves something else, or one file overwrites the other |

## Adapting an older script

1. Add the `//RUN` lines.
2. Replace fixed output folders by `./`.
3. Read the values you change from `args` instead of editing the source.
4. Print `[config]`, `[steps]` and `ALL DONE`.
