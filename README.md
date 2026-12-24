# COMSOL runner

Submit Java scripts or COMSOL model files with `comsolq`. The engine starts each run when it fits,
watches its logs and checks the output files. Use `wait` to learn how a batch ended and `fetch` to copy
results into your project. The owner manages the same queue from Queue, Files and Settings.

```text
 comsolq or window --> queue engine --> local COMSOL
                          |       \-- SSH --> optional helper --> COMSOL
                          v
                   database and job folders
```

**First development build.** [Local Windows tests](docs/testing.md#windows-queue-with-local-comsol)
ran a script on CPU and GPU, ran its saved model and recovered a live solve after a controlled engine
restart. The helper tests use two processes on one computer with a stand-in for COMSOL. Real deployment,
remote solves, login recovery and daily use still need checks. Ask before running COMSOL on another computer.
See the [guide](docs/agents/README.md) for a first job and the [roadmap](plan/roadmap.md) for open checks.

## Look at the design

Open [`design/index.html`](design/index.html) in a browser. Nothing has to be installed. The jobs are invented.
Time runs 12 times as fast, and new ones come in by themselves.

| Page | To try |
|---|---|
| Queue | Zoom in on the shared time axis and select a run to see its slots. Drag a waiting row to change its order. Edit priority, cores or target computer. See ended jobs below the waiting ones. |
| Files | Tick some jobs, choose "Solved models", delete, undo. |
| Settings | Drag the white line of cores or memory. Add a third computer with any name and address. |

[`#scene=cutoff`](design/index.html#scene=cutoff) shows a Cutoff job after it interrupts another run.
[`#scene=empty`](design/index.html#scene=empty) shows the pages before the first job.

## Build and run

Needs Rust 1.95 or newer, on Windows also Node 22.12 or newer and Microsoft's C++ Build Tools, on the Mac Xcode.

| | Windows | Mac |
|---|---|---|
| Engine and command | `cargo build` | `cargo build` |
| Window, first time | `npm ci` in `frontend/windows` | |
| Window with an example, without an engine | `npm run example` there | `zsh frontend/mac/build.sh`, then `open "frontend/mac/.generated/COMSOL runner.app" --args --example` |
| Window | `npm run app` there, after `cargo build` | the same without `--args --example` |
| Command | `target\debug\comsolq help` | `target/debug/comsolq help` |
| Project regression (T3) | `py -3 tools/check.py` | `python3 tools/check.py` |
| Preview the 48 jobs without running them | `py -3 tools/check_scenarios.py` | `python3 tools/check_scenarios.py` |

See [test commands by tier (T1–T6)](docs/testing.md#test-commands-by-tier) for focused tests,
[48-job replay](docs/scenarios.md#choose-a-run), two-computer checks and overnight runs.

Development builds run directly. Start the engine from the window or with `comsolq engine start`.
Closing the window leaves it running. Stop it with `comsolq engine stop`. The queue database and log
live in `~/.comsol-runner`. Login setup is optional. For tests use an empty `COMSOLQ_HOME`.

### Standalone builds

Run these commands from the repository root. Paths below assume Cargo's default target folder.
On Windows, build the web files before compiling the window that includes them.

```powershell
Push-Location frontend/windows
npm ci
npm run vite:build
Pop-Location
cargo build --locked --release -p comsolq -p comsolq-engine -p comsol-runner-windows --features comsol-runner-windows/custom-protocol
.\target\release\comsol-runner.exe --example
```

Keep `comsol-runner.exe`, `comsolq.exe` and `comsolq-engine.exe` together. On the Mac the app includes
its own engine. Keep the command and its engine together in `target/release`.

```sh
cargo build --locked --release -p comsolq -p comsolq-engine
zsh frontend/mac/build.sh release
open "frontend/mac/.generated/COMSOL runner.app" --args --example
```

To open the live window, omit `--example` on Windows or `--args --example` on the Mac.

## What is where

| Folder | Contents |
|---|---|
| [`backend/`](ARCHITECTURE.md) | Rust: the engine, what the pages show, the command `comsolq`, and what they share. In the engine also its [database](backend/engine/database/README.md), a COMSOL script that runs a model file, and one that measures how much memory models need |
| [`frontend/`](ARCHITECTURE.md) | the windows: `windows/` with Tauri and React, `mac/` in SwiftUI |
| [`design/`](design/index.html) | the three pages as plain HTML, CSS and JavaScript, with a simulated engine |
| [`plan/`](plan/) | [requirements](plan/requirements.md) with the owner's words, [design](plan/design.md), [roadmap](plan/roadmap.md) |
| [`docs/agents/`](docs/agents/README.md) | how an AI agent controls the runner: [guide](docs/agents/README.md), [commands](docs/agents/commands.md), [script rules](docs/agents/script.md), [memory](docs/agents/memory.md), [problems](docs/agents/problems.md), [example script](docs/agents/TipSweep.java) |
| [`research/`](research/README.md) | what our own runs show, how much memory models need, how an AI agent can be told something, existing tools, COMSOL's licence, interfaces, Rust and Tauri |
| [`tools/`](tools/check.py) | project checks, engine measurements and the optional [Windows restart check](docs/testing.md#windows-engine-restart) |

How the code is divided is in [ARCHITECTURE.md](ARCHITECTURE.md), rules for changing it in
[AGENTS.md](AGENTS.md).

COMSOL and COMSOL Multiphysics are trademarks of COMSOL AB. This project is independent of the company.
