# Database

One SQLite file on the computer that has the queue. It keeps the queue, the history, and what lies in
the job folders. The other computers have no database.

| File | Contents |
|---|---|
| [`schema.sql`](schema.sql) | all tables, rules and indexes, with a comment on every column that needs one |
| [`check.py`](check.py) | builds the database with 12,000 jobs and tries it out: `py -3 check.py`, 20 seconds |

## Tables

```text
 submission --< job --< attempt --< step         one row per solved step
     |           |         |
     |           |         +------< warning      stuck, slow, GPU not used, ...
     |           +------< event_job >--- event   everything that happened, with undo
     +------< file                               what lies in its folder, in five categories
     +------< message                            what the agent was told, and whether it read it

 machine                                         this computer and the ones reached by SSH
 project_registry --< experiment --< job         a project code, numbered inputs and their runs
 memory_sample                                   physical RAM use, capacity and pressure by computer
 setting                                         who paused the queue and other global preferences
 submission_source                               project path for ownership checks
 submission_receipt                              saved answer to a keyed submission
 job_input                                       checked script and expected files for one job
 run_control                                     process group and folder for one attempt
 mesh                                            measured unknowns for one input fingerprint
 timeline                                        ended job IDs, interrupted attempts and imported runs
```

| Question | Answered by |
|---|---|
| What did the agent ask for? | `submission` (one command, one folder), `job` (one run, with its file, parameters, priority and wishes) |
| What did it get, and what did it need? | `attempt`: computer, cores, memory, GPU, steps, what its solver asked for, peak memory, times |
| How long will this one take? | earlier `attempt` rows of the same `setup`, then those of the same batch |
| How much memory will it need? | what the solver asked for and the peaks in `attempt`: of the same `setup`, then of the same script, then of jobs with a similar number of `unknowns` and the same kind |
| Does the agent know that its work is done? | `message`: written, handed over, read; `submission.session` says where to |
| Was this exact work done before? | For a numbered job, `experiment.input_signature` checks the inputs and `job.dedup_scope` groups runs by experiment and target. Other jobs use `job.fingerprint`. |
| What takes space, and what may be deleted? | `file`: folder, category, size, fetched or not |
| What happened to this job? | `event_job`, then `event` |

## Decisions

- **Only the engine opens the file.** Windows and commands ask the engine. So there is
  one writer, and every change passes the same checks.
- **Rules live in the database where one statement can hold them.** One job at a time on a GPU,
  one running start per job, no duplicate work, no return from "done" to "running", no deleting of
  files that a job still needs. A mistake in the engine is then an error message, not a damaged
  queue.
- **One table for all files**, sorted like the folders: original, results, model, logs, other. The
  page and `comsolq files` read the same rows, and a cleaning is one statement.
- **A deletion is saved before it is carried out**, and all its files get the same time. That is how
  `undo` finds them again. If the engine is ended in between, it goes on with the rest when it starts.
  The row stays, so the job can say who deleted its files and when.
- **State and event are saved in one transaction.** The list and the history cannot disagree.
- **So is the message about it.** The end of the last run and the message to the agent are one save.
  If the engine is ended in between, it still has the message and delivers it at the next start. A
  rule allows one end per submission, so ten files can never become ten messages. `question_at`,
  `told_at` and `rest_held_at` say what was asked or told before the end, so nothing comes twice.
- **Every run names its own file.** One command can hand in ten files of different kinds. So script,
  study and kind belong to `job`, and the original files to the submission, because its runs share them.
- **Measuring leaves the job waiting.** A probe can even run before submission. Its reading goes in
  `mesh`, with a history event for a waiting job. Only solves count as attempts for retries and undo.
  The planner shares the larger reading of the first and last run of one file in a batch. It never
  saves that estimate as a measurement of another run.
- **A start that found no room is kept.** The row says what its solver asked for and why the job waits
  again (`requeued_why`). So the engine knows how often it has tried, and books the right number next
  time. Estimates of time leave such starts out.
- **The standard cases need no table.** Until a computer has real runs, the engine takes the values it was
  delivered with, [`memory-cases.csv`](../src/memory/memory-cases.csv).
- **One event can be about many jobs.** A command that changes a batch is one event with one undo,
  and still belongs to the history of each run.
- **Every save reaches the disk** (`synchronous = FULL`, write-ahead log). It costs 2 ms and
  happens about once per solved step. A power cut then loses nothing that was reported as saved.
- **Another computer needs no database.** What happens there stands line by line in the job's own
  `runner.log`. `attempt.heard` is the number of lines taken over, so after a lost connection the rest
  follows, and nothing counts twice.
- **Any number of computers.** One has no address: that is this one. The others have the address for
  `ssh`. One that is removed keeps its row, because its past runs point to it.
- **Large things stay outside.** Logs and output files live in the job's folder. The database holds
  their path, size and checksum. The use of processor and memory is in the `usage.csv` of each run.

The file is `~/.comsol-runner/runner.db`. Once a day the engine writes a copy to
`~/.comsol-runner/backup/` and keeps the last seven. It must not lie in a synchronised folder
such as OneDrive, which could copy it half written.

The engine saves a copy of a version 1 through 13 database in `backup/` before applying the remaining
parts of `schema.sql` in one transaction. A job without checked inputs has no `job_input` row
and cannot start. Version 3 records the RAM part of a Windows reservation separately from the
total request. A refused allocation gives only a lower bound. A waiting job can fail without
starting when a measured request for the same work exceeds every computer's limit.
The reason for a stop under memory pressure stays in `run_control` across an engine restart.
Version 4 keeps mesh readings across restarts, including those from `comsolq measure`.
Version 5 indexes every ended job, including jobs that were run again. A local end and its
timeline entry are saved together. Undoing a stop before the job ever started returns it to
the waiting list. Imports are stored separately from jobs, keyed by source and job ID.
The engine caches the newest 60 runs and the total. Older pages use the same ordered index.
Version 6 adds Cutoff (0) to High (1), Medium (2) and Low (3). All existing numbers stay the same.
`attempt.cutoff_id` records which Cutoff asked a worker to stop. Only a confirmed stop saves a
read-only `Attempt N` in the timeline and returns the job to its original place with reason `restart`.
The `cutoff_holds` view keeps that job waiting until the Cutoff ends, is paused or loses its priority.
An explicit stop cancels the retry. Imports can fill in missing computer details and priority once.
Version 7 adds `memory_sample`. The queue timestamps each helper report on arrival. It keeps 25 hours
of observations, saving a batch every 30 seconds and on shutdown. An unexpected exit can lose the
last batch. On each computer the chart keeps the most severe observation in each time interval,
breaking ties by the highest share of RAM used. Historical pressure can include Windows Commit. New RAM samples use only physical RAM.

Version 8 adds `watch_event`. The queue saves a snapshot at startup and appends changes to
job status and progress even while no client is connected. The last 4,096 publications share
one sequence across all projects. A random cursor identifies each position across restarts
and backup restores. Insertion and expiry commit together. Machine samples and predictions
alone leave the log unchanged.

Version 9 adds [experiment numbers](../../../docs/agents/commands.md#project). A project code
identifies one project across local paths. Within it, the round, task and parameter set together
identify one experiment. The queue assigns numbers, checks the input signature and saves the
jobs in one transaction. A preview rolls it back. Old jobs keep `experiment_id` empty. The
migration keeps their J numbers, relationships, files and original duplicate checks.
An explicit [link](../../../docs/agents/commands.md#project) sets `experiment_link` on a
finished job. It joins that experiment for reporting and keeps its old duplicate scope.

The generated `job.dedup_scope` tracks the requested computer, even after an edit or undo.
One numbered experiment can run on several computers. Auto has its own scope while waiting.
For a solve the queue records the assigned computer's code in `attempt.machine_code`.
Changing `machine.code` later leaves saved attempts unchanged. A display label may occur on
several runs. File ownership, result transfers and recovery still use job and attempt IDs.

Version 10 adds `job.python`. It holds the checked environment name, required packages, inputs
and output patterns as JSON. Existing jobs keep NULL. For Python, `attempt.cpu_seconds`
records total user and kernel CPU time when the worker can read the exit counters. An
unobserved exit leaves it NULL. The queue checks a submission's
`--request-id` within its original project folder, including the helper identity for remote
projects. It saves the input signature and full reply in `submission_receipt` in the same
transaction as the jobs, even when every requested run already exists. A retry with the same
files, parameters, targets and options gets that reply again, including after a restart or
when using `--again`. A changed request needs a new key. Previews never reserve a key.

Version 12 preserves each machine's booking budget and allows it to exceed installed RAM.
It adds per-machine Hold, Freeze and Stop thresholds for system RAM use, defaulting to 90%, 95% and 97%.
Version 13 copies the old recording flag and interval into each machine and removes the global setting.
New machines record every 5 seconds. The history and live protection remain independent of this choice.

Version 14 stores each job's retry limit at submission. The queue starts with one retry.
A change to the default applies only to new submissions. A replacement inherits its source
limit unless the caller overrides it. A non-null `attempt.retry_error` marks a failure that
queued a retry. The queue counts those rows across all computers, including older resource
retries. A Cutoff restart has a separate handover and spends no failure retry.

## Tried out on 2026-12-22

Windows machine, 12,000 jobs in 1,600 folders, 480,000 steps, 92,000 files:

| Check | Result |
|---|---|
| Wrong data | 33 kinds refused, 15 allowed changes accepted |
| 19 queries of the engine | none reads a whole table; the slowest, a text search through all ended jobs, takes 10 ms |
| Size of every folder by category | about 60 ms. Needed once, when the engine starts; then it keeps the sums up to date. |
| Save one solved step | 2 ms |
| Move a job to the front of 103 | 3 ms |
| Clean two categories of 50 folders, 1,300 files | 22 ms, taken back in 15 |
| Writer killed in the middle, 3 times | every confirmed save was there, file intact |
| Size | 27 MB, daily copy in 0.3 s |
