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
 setting                                         who paused the queue
```

| Question | Answered by |
|---|---|
| What did the agent ask for? | `submission` (one command, one folder), `job` (one COMSOL run, with its file, parameters, priority and wishes) |
| What did it get, and what did it need? | `attempt`: computer, cores, memory, GPU, steps, what its solver asked for, peak memory, times |
| How long will this one take? | earlier `attempt` rows of the same `setup`, then those of the same batch |
| How much memory will it need? | what the solver asked for and the peaks in `attempt`: of the same `setup`, then of the same script, then of jobs with a similar number of `unknowns` and the same kind |
| Does the agent know that its work is done? | `message`: written, handed over, read; `submission.session` says where to |
| Was this exact work done before? | `job.fingerprint` |
| What takes space, and what may be deleted? | `file`: folder, category, size, fetched or not |
| What happened to this job? | `event_job`, then `event` |

## Decisions

- **Only the engine opens the file.** Panel, command line and agents ask the engine. So there is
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
- **Measuring and solving are two starts of the same job.** While only the mesh is built the job
  still waits. Estimates of time and memory use the solving starts only.
- **A start that found no room is kept.** The row says what its solver asked for and why the job waits
  again (`requeued_why`). So the engine knows how often it has tried, and books the right number next
  time. Estimates of time leave such starts out.
- **The standard cases need no table.** Until a computer has real runs, the engine takes the values it was
  delivered with, [`memory-cases.csv`](../engine/memory-cases.csv).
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

Later changes come as numbered files next to `schema.sql`. The engine makes a backup and runs those
that are newer than the file's `user_version`.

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
