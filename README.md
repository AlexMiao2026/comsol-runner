# COMSOL runner

One queue for all COMSOL runs on several computers: now a Windows PC with a GPU and a Mac, later perhaps a
third one. AI agents hand in scripts or model files by command. The runner decides where and when each one
runs, watches it, checks its output files, keeps them until they are fetched, and reports back. What is
computed does not matter to it. The owner sees and changes everything on three pages.

```text
 AI agents --- comsolq ----+
                           +--> ENGINE (Rust) -----> COMSOL on this computer
 owner ------- 3 pages ----+      |        \--SSH--> COMSOL on the Mac, on a third computer
               (Tauri)            v
                        database, one folder for each job
```

**Status 2026-12-22: planned and designed, not built.** The three pages can be clicked through with
simulated data. The database, the example script, the script for model files and the memory tests were
done for real. The engine, the app and the command `comsolq` do not exist yet. The next step is M1 of
the [roadmap](plan/roadmap.md).

## Look at the pages

Open [`ui/index.html`](ui/index.html) in a browser. Nothing has to be installed. The jobs are invented. Time
runs 12 times as fast, and new ones come in by themselves.

| Page | To try |
|---|---|
| Queue | Drag a waiting block in the schedule to another time or computer, or its lower edge for fewer cores. Open a job for its parameters. Change priority, cores or computer in the list. Tick several and stop them. |
| Files | Tick some jobs, choose "Solved models", delete, undo. |
| Settings | Drag the white line of cores or memory. Add a third computer with any name and address. |

`ui/index.html#scene=empty` shows them before the first job.

## What is where

| Folder | Contents |
|---|---|
| [`plan/`](plan/) | [requirements](plan/requirements.md) with the owner's words, [design](plan/design.md), [roadmap](plan/roadmap.md) |
| [`docs/agents/`](docs/agents/README.md) | how an AI agent controls the runner: [guide](docs/agents/README.md), [commands](docs/agents/commands.md), [script rules](docs/agents/script.md), [memory](docs/agents/memory.md), [problems](docs/agents/problems.md), [example script](docs/agents/TipSweep.java) |
| [`ui/`](ui/index.html) | the three pages: plain HTML, CSS and JavaScript; `sample-feed.js` is the simulated engine |
| [`engine/`](engine/) | so far two COMSOL scripts: `RunModel.java` runs a model file, `MemoryCases.java` measures how much memory models of a known size need. `memory-cases.csv` holds the results. |
| [`database/`](database/README.md) | tables, decisions and a test with 12,000 jobs |
| [`research/`](research/README.md) | what our own runs show, how much memory models need, how an AI agent can be told something, existing tools, COMSOL's licence, interfaces, Rust and Tauri |

COMSOL and COMSOL Multiphysics are trademarks of COMSOL AB. This project is independent of the company.
