# Working on the COMSOL runner

For agents that change this project. How to *use* the runner is in [docs/agents/](docs/agents/README.md).

- Read [ARCHITECTURE.md](ARCHITECTURE.md) first: three blocks, one folder for each page, who may use whom.
  [README.md](README.md#build-and-run) has the commands to build and run.
- For Python jobs, read the [execution path](docs/python-jobs.md) and [client guide](docs/agents/python.md).
  Keep optimization strategies outside the engine.
- Use the `builder-workflow` skill and [Builder](README.md#with-builder) for builds. Check `./builder catalog --json`
  in `Rust_Tauri/builder_app` first (`.\builder.cmd` on Windows). Recipes live in `tools/builder/src`.
- On a Mac, Builder can place Cargo output on another volume. Before running Cargo by hand, export `CARGO_TARGET_DIR`
  as the output of `builder target-dir comsolrunner --root "$PWD" --default target`, run from `builder_app`'s launcher.
- What is wanted is in [plan/requirements.md](plan/requirements.md) in the owner's own words, how it should
  work in [plan/design.md](plan/design.md). The [roadmap](plan/roadmap.md) says what comes next and how each
  step is checked.

## Rules

- **A page never uses the folder of another page.** What two of them need goes into `shared`.
- **Logic goes into `backend/`.** A front end that needs an `if` about jobs, files or computers needs another
  field in its view.
- **Keep the five approved pages** Queen (`queue` in code), Jobs, Projects, Files and Settings.
  The [current design](plan/design.md#pages) supersedes the original three-page limit.
- Keep one interactive HTML file in each [design page folder](ARCHITECTURE.md#one-folder-for-each-page).
  [app.html](design/app.html) owns the window. [index.html](design/index.html) hosts layout checks.
  Use [the design guide](design/README.md) for file roles and A/B. The light preview is for review only.
  Keep experiments in [design/test/](design/test/README.md) under `YYYY-MM-DD-test-<topic>/`.
  Keep past designs in Git.
- **Nothing unfinished is shown.** No button without an effect, and no text about something that does not exist.
- **Everything on a page has a command.** Agents work with commands only.
- **Text on the pages** has at least 11 px and a contrast of 4.5:1. Dark only. Red and amber are for failures
  and warnings.
- **Files, code, comments and texts on the pages are in simple English.**
- **This repository is public.** No names of people, real projects, computers or addresses, and nothing about
  the owner's licence. Examples use `fan-noise`, `snap-clip`, `motor-mount` and `layer-stack`.
- **Ask before COMSOL runs on another computer** than the one you are on.

## Testing

Batch related changes. Preview `python3 -B tools/builder/test.py plan --paths <files>` from the root
(`py -3 -B` on Windows). Follow [the testing guide](docs/testing.md) and run the same scope once.
Set `RUN_HISTORY_SOURCE=codex` or `claude`. Use an empty `COMSOLQ_HOME` for engine tests.
Stop when changed behavior and affected callers have current evidence. Commit, push and handoff add
no tests. Report run ID, elapsed time, reused evidence and gaps. Reserve full regression for high risk
and release. Keep live, remote, visual and performance work separate.
