# Working on the COMSOL runner

For agents that change this project. How to *use* the runner is in [docs/agents/](docs/agents/README.md).

- Read [ARCHITECTURE.md](ARCHITECTURE.md) first: three blocks, one folder for each page, who may use whom.
  [README.md](README.md#build-and-run) has the commands to build and run.
- When the shared [Builder](README.md#with-builder) is available, use `.\builder.bat` or `./builder.command`
  with a named command for builds and launches. Use `info` to list commands and `--dry-run` to preview a build.
- What is wanted is in [plan/requirements.md](plan/requirements.md) in the owner's own words, how it should
  work in [plan/design.md](plan/design.md). The [roadmap](plan/roadmap.md) says what comes next and how each
  step is checked.

## Rules

- **A page never uses the folder of another page.** What two of them need goes into `shared`.
- **Logic goes into `backend/`.** A front end that needs an `if` about jobs, files or computers needs another
  field in its view.
- **Keep the five approved pages** Queen (`queue` in code), Jobs, Projects, Files and Settings.
  The [current design](plan/design.md#pages) supersedes the original three-page limit.
- **Nothing unfinished is shown.** No button without an effect, and no text about something that does not exist.
- **Everything on a page has a command.** Agents work with commands only.
- **Text on the pages** has at least 11 px and a contrast of 4.5:1. Dark only. Red and amber are for failures
  and warnings.
- **Files, code, comments and texts on the pages are in simple English.**
- **This repository is public.** No names of people, real projects, computers or addresses, and nothing about
  the owner's licence. Examples use `fan-noise`, `snap-clip`, `motor-mount` and `layer-stack`.
- **Ask before COMSOL runs on another computer** than the one you are on.

## Before you hand over

```text
py -3 tools/check.py          on Windows
python3 tools/check.py        on the Mac
```

It checks the rules for folders and colours, then builds and tests everything this system can build. After a
change to `backend/pages` or to a window, run it on both, and look at the pages in the window itself.
Tests of the engine use an empty folder (`COMSOLQ_HOME`), never `~/.comsol-runner`.
