# COMSOL runner

Submit COMSOL Java scripts, model files or [Python jobs](docs/agents/python.md) with `comsolq`.
The engine starts each run when it fits, watches its logs and checks the output files. Use `wait`
for a batch or `watch` and `fetch` to collect each result as it arrives. The owner manages the same
queue from Queen, Jobs, Projects, Files and Settings.

```text
 comsolq or window --> queue engine --> local COMSOL or Python
                          |       \-- SSH --> optional helper --> COMSOL or Python
                          v
                   database and job folders
```

**First development build.** [Local Windows tests](docs/testing.md#windows-queue-with-local-comsol)
ran a script on CPU and GPU, ran its saved model and recovered a live solve after a controlled engine
restart. Local helper tests use two processes with a stand-in for COMSOL. Real deployment,
remote COMSOL solves, login recovery and daily use still need checks. Ask before running COMSOL on another computer.
See the [guide](docs/agents/README.md) for a first job and the [roadmap](plan/roadmap.md) for open checks.
To integrate another app, use the [comsolq CLI and JSON reference](docs/agents/cli-api.md)
for command examples, field definitions and a [resumable job subscription](docs/agents/cli-api.md#watch).
The [Python SDK](sdk/python/) calls this same CLI. The [optimization example](examples/async_optimization/)
feeds results back to three independent strategies. See the [architecture audit](docs/python-jobs.md)
for scheduling, recovery and storage.

## Look at the design

Open [the app preview](design/app.html) in a browser. Nothing has to be installed.
Use [the layout audit](design/index.html) to resize the window, switch between the dark design
and a light review palette, or check for clipped text and overflow. The desktop apps are dark only.
See [the design guide](design/README.md) for page ownership, A/B comparisons and experiments.
Both desktop apps include Projects. Use `comsolq projects [NAME]` to browse from a terminal.
Jobs and file times are simulated. Time runs at normal speed. No new jobs arrive on their own.
The [screenshots](design/previews/) are static references at 1464 × 916. Edit the linked HTML pages below.

Queen starts with the last 15 minutes. Scroll or pinch to zoom. While **Live** is green,
the right edge follows **Now** at every zoom level. Drag the ruler or a run to the right
to look back, then zoom around the pointer. Drag left to the latest time or click **Live**
to follow again. Settings offers preset ranges. The window remembers custom ranges too.
**Compress idle** folds time when every computer was idle into thin bands, including the gap
after the last run. Hover over a band to see its duration.

**Now** shows the current time and progress even when you look back.
CPU, GPU and Memory show current use across the whole computer. Turn on
**Show RAM bars** in Settings to compare earlier readings across computers.

Each concurrent job gets a row. The count below the computer name shows booked cores and the
limit in Settings. Hover over a bar to see its original slots. Changing the limit affects
new bookings. All recorded runs and running jobs keep their bars.

**Next up** shows one group of waiting jobs. Each computer gets
its full CPU, memory and GPU limits once for this group. The remaining jobs stay in the waiting list.
The preview gives no start or finish times and reserves no resources. When cores free up, the
engine tries jobs in priority order. If one cannot fit, it tries others of the same priority
before moving on to lower priorities.

| Page | To try |
|---|---|
| [Queen](design/queue/queue.html) | Filter Run timeline and Job queue independently by project, state or text. Expand or collapse Running, Queued and Finished. Click a row or bar to toggle its preview. Right-click a waiting row or a **Next up** bar to change resources or priority. Drag the handle to move a job and take the target row's priority. Expand **Finished** to check start and end times. |
| [Jobs](design/jobs/jobs.html) | Choose **Open in Jobs** on Queen to inspect a run. Search, filter by status, inspect parameters and logs, or change a queued job's settings. |
| [Projects](design/projects/projects.html) | Search or filter the project list. Open a job, view storage by category or go to Queen or Files with the project selected. |
| [Files](design/files/files.html) | Sort by type, creation time or last change. Select files and switch between **List** and **Tree**. Copy paths, choose **Remove**, review the exact paths and try undo. |
| [Settings](design/settings/settings.html) | Choose a computer to set its resource limits, memory pressure thresholds, recording interval and connection. Global controls the timeline and project codes. On the Mac card, try **Stop helper**, cancel the stop while jobs run or reconnect later. |

In [`#scene=offline`](design/app.html#scene=offline), click the yellow dot beside Mac to open
its card in Settings. Choose **Reconnect** there. Until it reconnects, **Last seen** shows the
last progress the Mac reported.

[`#scene=afternoon`](design/app.html#scene=afternoon) runs 12 times as fast and adds jobs as time passes.
[`#scene=cutoff`](design/app.html#scene=cutoff) shows a Cutoff job after it interrupts another run.
[`#scene=empty`](design/app.html#scene=empty) shows the pages before the first job.

## Build and run

The Mac build generates the Swift bindings on every run and only replaces changed inputs.
See [the binding checks and measurements](dev_note/2026-12-31-build-performance/README.md)
when updating UniFFI or changing how the window is built.

Use Rust 1.95 or newer and Python 3.9 or newer. Windows also needs the Python launcher,
Node 22.12 or newer and Microsoft's C++ Build Tools. On the Mac use Xcode.
For registered builds, start in the Builder App checkout with `./builder catalog --json` and
`./builder plan build comsolrunner dist --json` (use `.\builder.cmd` on Windows). Set
`RUN_HISTORY_SOURCE` before execution. The [recording guide](docs/testing.md#recording-standalone-commands)
covers commands run independently, including the Cargo examples below.

### With Builder

After reviewing the plan, use `./builder build comsolrunner dist --json` in Builder App.
For [focused checks](docs/testing.md#daily-selection), preview `python3 -B tools/builder/test.py plan`
in this repository and replace `plan` with `run` for the same selection.

The launchers in this repository call Builder General directly. Choose **R** in Builder General
or use its launcher. The launcher looks for `Rust_Tauri/builder_app/engine` under a parent folder. Set `BUILDER_HOME`
to the Builder folder if it lives elsewhere.

| Task | Windows | Mac |
|---|---|---|
| List commands | `.\builder.bat info` | `./builder.command info` |
| Check prerequisites | `.\builder.bat doctor` | `./builder.command doctor` |
| Preview a build | `.\builder.bat --dry-run build dist` | `./builder.command --dry-run build dist` |
| Open an existing build | `.\builder.bat run dist` | `./builder.command run dist` |

Builder General accepts the same commands after `comsolrunner`, for example `builder_general.bat comsolrunner info`.
Use `dev` for development, `test` for [current changes](docs/testing.md#daily-selection), `test full` for host regression, `build dist`, `build max` or `build release` for a tier,
and `build installer` to package Release and show the result in the file manager.
Use `build installer dist`, `build installer max` or `build installer release` to create the installer
without opening it or its folder. On a Mac, `app-self` installs and opens Max. To preview installation of a different tier, run
`./builder plan build comsolrunner dist --install comsolrunner --json` in the Builder App checkout.

### Development without Builder

| | Windows | Mac |
|---|---|---|
| Engine and command | `cargo build` | `cargo build` |
| Window, first time | `npm ci` in `frontend/windows` | |
| Window with an example, without an engine | `npm run example` there | `zsh frontend/mac/build.sh`, then `open "frontend/mac/.generated/COMSOL runner.app" --args --example` |
| Window | `npm run app` there, after `cargo build` | the same without `--args --example` |
| Command | `target\debug\comsolq help` | `target/debug/comsolq help` |
| Project regression (T3) | `py -3 tools/check.py --full` | `python3 tools/check.py --full` |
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
| [`design/`](design/app.html) | five preview pages in plain HTML, CSS and JavaScript, with a simulated engine |
| [`plan/`](plan/) | [requirements](plan/requirements.md) with the owner's words, [design](plan/design.md), [roadmap](plan/roadmap.md) |
| [`docs/agents/`](docs/agents/README.md) | how an AI agent controls the runner: [guide](docs/agents/README.md), [commands](docs/agents/commands.md), [script rules](docs/agents/script.md), [memory](docs/agents/memory.md), [problems](docs/agents/problems.md), [example script](docs/agents/TipSweep.java) |
| [`research/`](research/README.md) | what our own runs show, how much memory models need, how an AI agent can be told something, existing tools, COMSOL's licence, interfaces, Rust and Tauri |
| [`tools/`](tools/) | [project checks](tools/builder/test.py), engine measurements, the optional [Windows restart check](docs/testing.md#windows-engine-restart) and the [Builder adapter](tools/builder/) |

How the code is divided is in [ARCHITECTURE.md](ARCHITECTURE.md), rules for changing it in
[AGENTS.md](AGENTS.md).

COMSOL and COMSOL Multiphysics are trademarks of COMSOL AB. This project is independent of the company.
