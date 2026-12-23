# Existing queue tools, or a small custom controller

Should the [requirements](../../plan/requirements.md) be met by adopting a scheduler or by building one? Public pages and source code read on 2026-12-22.

Labels: **[V]** vendor docs or source code, **[Inf]** our inference. No independent or forum source was read, so nothing here is labelled independent or anecdote. **Not confirmed** = not seen on a page we opened.

## Short answer

1. **Build the small controller and copy rules from the tools below.** [Inf]
2. No tool was confirmed to cover the must-haves on both machines. HTCondor: percent and web page not confirmed. xyOps: cores and memory are upper limits, not bookings, and Windows is not listed for its server [V]. Flamenco: booking of cores and memory, and ending the whole process tree, not confirmed.
3. The COMSOL parts stay ours with every tool: compile, count steps, stop gently, check outputs, choose cores. [Inf]
4. If building is rejected, take HTCondor. It alone was confirmed to change priority in the queue and to take requests for cores, memory and GPU [V]. The price is setup: its Mac service is installed by hand as root, and on Windows a password must be stored before jobs run as the owner instead of a temporary account [V].
5. The design draft lacked two rules these tools have: a time limit for the gentle stop, and a pause for a machine that keeps failing. [Inf] Both are in the [design](../../plan/design.md) now.

## Comparison

All cells are [V]. Links are under Sources.

| Tool | Windows worker | macOS arm64 worker | Priority after submit | Cores, memory, GPU per job | Percent | Cancel ends the whole tree on Windows | Web page | Access for agents | Release, licence, needs |
|---|---|---|---|---|---|---|---|---|---|
| **HTCondor** | yes | partly: macOS 13 or later, arm64 not confirmed | yes | yes, all three | not confirmed | partly: a soft stop reaches only the parent, a forced stop ends all | not confirmed | command line; JSON not confirmed | 26.2.2; date and licence not confirmed |
| **xyOps** | yes, x64 | yes | partly: on/off flag set at start, later change not confirmed | no: upper limits that can abort the job | yes | partly: only in `all` mode, the default ends the parent | yes | HTTP API, command line | release not confirmed; BSD-3; server on Linux, macOS or Docker; Node.js, SQLite |
| **Flamenco** | yes | yes, "preliminary" in 3.3 | yes | not confirmed | yes, per step | not confirmed: no kill step in the runner file we read | yes | API | 3.9.3, 2026-07-23; GPL-3.0-or-later; SQLite |
| **Afanasy** (CGRU) | yes | not confirmed: the docs say "Was not checked" | not confirmed | partly: capacity slots, checks of free memory and GPU memory | yes | not confirmed | yes | JSON API | 3.4.1, 26 April, year not shown; licence not confirmed |
| **Nomad** | yes | not confirmed | not confirmed | not confirmed; `raw_exec` tasks run "without any isolation" | not confirmed | yes, through a job object | not confirmed | not confirmed | not confirmed |
| **pueue** | yes | yes | partly: the order can be changed | not listed: only a number of tasks per group | not listed | not confirmed | not listed | JSON status and log | 4.0.5, 2026-11-18; MIT or Apache-2.0; one machine only |

Ruled out:

| Tool | Deciding fact [V] |
|---|---|
| Slurm | "has run on macOS in the past, but does not currently"; Windows is not on its platform list |
| Ray | clusters of several machines "are only supported on Linux" |
| Celery 5.7 | "Windows is no longer supported" |
| HyperQueue | the project page names only a Linux x64 download |
| Deadline 10 | maintenance mode announced from 2025-11-07; needs a shared repository and a database |
| Deadline Cloud | has workers for Windows and arm64 Macs, but is an AWS service with a charge per worker |
| OpenCue | needs its Cuebot server first; native Windows and macOS workers not confirmed |

Not judged, because no page was read: Dask distributed, Prefect, Huey, ClearML Agent, GitHub Actions, Buildkite.

## What stays custom

"Built in" is [V], "ours" is [Inf].

| Part | HTCondor | xyOps | Flamenco |
|---|---|---|---|
| Compile, collect, check (R3, R5) | ours | ours | ours |
| Percent from counted steps (R6) | ours, display not confirmed | ours, shown by xyOps | ours, hand-over not confirmed |
| Gentle COMSOL stop, then kill (R4) | ours | ours | ours |
| Cores by kind of study, machine that finishes first (R2) | ours, passed on as request and rank | ours | ours |
| Booking cores, memory and the GPU (R2) | built in | ours | not confirmed |
| Changing priority in the queue (R4) | built in | not confirmed | built in |
| Panel with the plan and all actions (R7) | ours | ours, or its own page | ours, or its own page |

- What remains is not clearly smaller than the custom controller. A tool saves the queue store, the worker loop and, with HTCondor, the booking. It adds a second system to install, update and debug on both machines, and an adapter to our panel. Code size was not measured. [Inf]
- The scale is small: at most 2 jobs at once so far, as stated for this task, and 225 of 243 timed logs took 10 minutes or less ([run history](run-history.md)).
- The network does not decide it. xyOps uses one port (5522) for page, API and workers, Flamenco listens on one (8080) [V], so the planned SSH tunnel could carry either [Inf].
- The advice changes with several users or more machines (HTCondor), or with an always-on Linux host or Docker on the desktop (xyOps). [Inf]

## Mechanisms to copy

The first three columns are [V], the last is [Inf].

| Mechanism | How the tool does it | Default | For our design |
|---|---|---|---|
| Silent machine | [Nomad](https://developer.hashicorp.com/nomad/docs/job-specification/disconnect) can call its jobs "unknown" instead of "lost", and `reconcile` picks the copy to keep when it returns | lost at once unless `lost_after` is set | Confirms the draft: the Mac's jobs go on. Never start a second copy on a guess |
| Lost job | [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/servers.md) shows a worker offline when the connection drops and gives the job up later. [Flamenco](https://projects.blender.org/studio/flamenco/raw/branch/main/internal/manager/config/defaults.go) has a worker timeout | xyOps 120 s, Flamenco 1 min | Show "not reachable" after 1 min. Do not copy the giving up: a sleeping laptop would trigger it |
| Soft, then hard stop | [Open Job Description](https://github.com/OpenJobDescription/openjd-specifications/wiki/2023-09-Template-Schemas) sends SIGTERM, waits, then kills the entire process tree | 120 s for the main action, 30 s otherwise, at most 600 s | Added to the design: offer the kill when a gentle stop takes longer than 120 s |
| Tree kill on Windows | [Nomad](https://raw.githubusercontent.com/hashicorp/nomad/main/drivers/shared/executor/executor_windows.go) puts children in a job object that ends them with its executor. [xySat](https://raw.githubusercontent.com/pixlcore/xysat/main/lib/job.js) follows parent links and ends each process | none | Follow parent links. A job object that kills on close would end COMSOL whenever our worker restarts |
| Stuck job | [Afanasy](https://cgru.readthedocs.io/en/latest/afanasy/job_block.html) stops a task whose percent stays the same too long. [HTCondor](https://htcondor.readthedocs.io/en/latest/man-pages/htcondor-jdl.html) puts a job that runs too long on hold | Afanasy: set on the server; HTCondor: not stated | Confirms the draft: mark the job, do not end it |
| Failing machine | [Flamenco](https://projects.blender.org/studio/flamenco/raw/branch/main/internal/manager/config/defaults.go) has a blocklist threshold and a soft-fail count. [Afanasy](https://cgru.readthedocs.io/en/latest/afanasy/job_block.html) avoids a host after a number of errors and forgives it after a set time | Flamenco 3 and 3, Afanasy from user settings | Added to the design: pause a machine after 3 different scripts fail on it in a row, or one broken machine fails the whole queue |
| Draining | [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/servers.md): a disabled server gets no jobs but stays online | none | Same as `machine --pause` |
| Match, then rank | [HTCondor](https://htcondor.readthedocs.io/en/latest/man-pages/htcondor-jdl.html) keeps machines that meet `requirements`, then prefers the highest `rank` | not stated | Filter by memory, GPU and cores, then rank by expected finish |
| Cores chosen by the scheduler | [Afanasy](https://cgru.readthedocs.io/en/latest/afanasy/job_block.html) scales a job between two factors to fit free capacity and writes the number into the command | fixed size | Confirms the draft. Let a job state a minimum and a maximum |
| Queue order | [HTCondor](https://htcondor.readthedocs.io/en/latest/man-pages/condor_prio.html): any whole number, higher first. [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/limits.md): priority, then oldest; within a shared limit a blocked first job holds back the rest | HTCondor 0, xyOps off | Keep the draft's gap filling, which avoids that block |
| Reported percent | [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/plugins.md) reads a JSON line with `progress` from 0 to 1, or a line such as `45%` | none | Accept such a line from scripts whose steps cannot be counted |
| Retry | [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/limits.md), with retries on, repeats jobs lost with their machine but not jobs a user stopped | on for lost, off for stopped | Confirms "queued again once" after a restart |
| Queue store | [Flamenco](https://projects.blender.org/studio/flamenco/raw/branch/main/internal/manager/config/defaults.go) and [xyOps](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/hosting.md) use SQLite | Flamenco checks the file every 10 min | Confirms SQLite. Check the file at start |

No page we read covers gap filling with time estimates, priority that grows with waiting time, or safe double submission. The draft has its own rules for the first and the last.

## Warnings from the vendors

No failure reports were collected, because forums and issue trackers were not searched.

- HTCondor's soft stop on Windows is a WM_CLOSE message to the parent process [V], so it cannot replace COMSOL's stop file [Inf].
- Nomad may leave processes behind when a program opens its own process group and does not forward signals. [V]
- Ray clusters on Windows or macOS need a special switch and run at the user's own risk. [V]
- The Windows soft stop of Open Job Description is still "WORK IN PROGRESS". [V]

## Not found or not confirmed

- Most pages were read as extracts from a fetch tool. The HTCondor job-language page was read only in part, so its lease settings are missing.
- Flamenco's manual refused automated reading (HTTP 403). The meaning of its timeouts and thresholds is taken from their names in the code.
- Whether Flamenco can book cores or memory. If it can, and also ends the process tree, it is a real alternative. [Inf]
- xyOps mentions a job `weight` (default 1). Whether it can stand in for cores was not read.
- HTCondor: ports, and whether jobs can report a percent.

## Sources (all read 2026-12-22)

- HTCondor 26.2.2: [Windows](https://htcondor.readthedocs.io/en/latest/platform-specific/microsoft-windows.html), [installation](https://htcondor.readthedocs.io/en/latest/getting-htcondor/index.html), [macOS as root](https://htcondor.readthedocs.io/en/latest/getting-htcondor/install-macos-as-root.html), [condor_prio](https://htcondor.readthedocs.io/en/latest/man-pages/condor_prio.html), [job language](https://htcondor.readthedocs.io/en/latest/man-pages/htcondor-jdl.html), [versions](https://htcondor.readthedocs.io/en/latest/version-history/index.html)
- xyOps, main branch, undated: [project page](https://github.com/pixlcore/xyops), docs [hosting](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/hosting.md), [servers](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/servers.md), [limits](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/limits.md), [plugins](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/plugins.md), [events](https://raw.githubusercontent.com/pixlcore/xyops/main/docs/events.md); its worker [xySat](https://github.com/pixlcore/xysat) and [job.js](https://raw.githubusercontent.com/pixlcore/xysat/main/lib/job.js)
- Flamenco, main branch: [changelog](https://projects.blender.org/studio/flamenco/raw/branch/main/CHANGELOG.md), [defaults.go](https://projects.blender.org/studio/flamenco/raw/branch/main/internal/manager/config/defaults.go), [cli_runner.go](https://projects.blender.org/studio/flamenco/raw/branch/main/internal/worker/cli_runner/cli_runner.go)
- Afanasy, undated: [job block](https://cgru.readthedocs.io/en/latest/afanasy/job_block.html), [render](https://cgru.readthedocs.io/en/latest/afanasy/render.html), [contents](https://cgru.readthedocs.io/en/latest/), [releases](https://github.com/CGRU/cgru/releases)
- Nomad, undated: [raw_exec](https://developer.hashicorp.com/nomad/docs/deploy/task-driver/raw_exec), [disconnect](https://developer.hashicorp.com/nomad/docs/job-specification/disconnect), [executor_windows.go](https://raw.githubusercontent.com/hashicorp/nomad/main/drivers/shared/executor/executor_windows.go)
- pueue: [project page](https://github.com/Nukesor/pueue), [releases](https://github.com/Nukesor/pueue/releases), 4.0.5 of 2026-11-18
- Open Job Description, 2023-09: [Template Schemas](https://github.com/OpenJobDescription/openjd-specifications/wiki/2023-09-Template-Schemas)
- Slurm 26.11: [platforms](https://slurm.schedmd.com/platforms.html). Ray, latest: [clusters](https://docs.ray.io/en/latest/cluster/getting-started.html). Celery 5.7: [FAQ](https://docs.celeryq.dev/en/stable/faq.html). HyperQueue, undated: [project page](https://github.com/It4innovations/hyperqueue)
- Deadline 10.4.3.4: [overview](https://docs.thinkboxsoftware.com/products/deadline/10.4/1_User%20Manual/manual/overview.html). Deadline Cloud, undated: [worker host](https://docs.aws.amazon.com/deadline-cloud/latest/developerguide/worker-host.html). OpenCue, undated: [RQD](https://docs.opencue.io/docs/getting-started/deploying-rqd/)
