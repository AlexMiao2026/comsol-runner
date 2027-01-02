# Calling comsolq from another app

Use `comsolq` as a child process. For a dashboard, start with `progress --all-projects --eta --json`
and `watch --reconnect --json`. For a single submission, keep its ID and call `wait ID --for 25m --json`.
The [command guide](commands.md) covers day-to-day use. This reference covers the public CLI and
the JSON a caller reads on Windows and macOS.
Examples are independent. Replace sample job IDs, paths, machine names and tokens with values
from your queue. Display messages and long arrays are shortened in some examples.

```text
App -> comsolq -> local engine -----------------> queue
               -> local helper -> linked engine -> same queue
App <- stdout (JSON or JSON Lines) + process exit code
```

## Command index

Start with the [one-shot Python caller](#launching-the-cli) or the
[Python subscriber with a saved cursor](#python-subscriber-with-a-saved-cursor).
The last column gives the first fields to read on success. A path starting with `[]` means
the root is an array. A [report](#responses-and-exit-codes) puts its payload under `data`.

| Task | Example | Read |
|---|---|---|
| [Check connectivity](#engine) | `comsolq engine status --json` | `running`, `machines` |
| [Whole queue](#progress-and-eta) | `comsolq progress --eta --json` | `remaining`, `percent`, `etaStatus` |
| [One project](#progress-and-eta) | `comsolq progress --project fan-noise --eta --json` | `project`, `estimatedFinishAt` |
| [Every project](#progress-and-eta) | `comsolq progress --all-projects --eta --json` | `[].project`, `[].remainingSeconds` |
| [One batch](#progress-and-eta) | `comsolq progress --batch J142 --eta --json` | `batch`, `done`, `failed` |
| [Subscribe and resume](#watch) | `comsolq watch --reconnect --json` | One line per event, `type`, `jobs`, `removed`, `progress`, `cursor` |
| [List live jobs](#list) | `comsolq list --state running --json` | `jobs[]`, `batches[]`, `nextUp[]` |
| [Find ended jobs](#history-and-show) | `comsolq list --ended --last 1d --json` | `data.jobs[]` |
| [Inspect a run](#history-and-show) | `comsolq show J142.4 --log --json` | `data.jobs[0]` |
| [Project overview](#projects) | `comsolq projects --json` or `comsolq projects fan-noise --json` | `[].summary` or `runs[]`, `storage` |
| [Estimate RAM](#measure) | `comsolq measure --unknowns 500000 --kind sweep --json` | `data.memory` |
| [Submit or rerun](#submit-and-again) | `comsolq submit TipSweep.java --dry-run --json` or `comsolq again J141 --dry-run --json` | `data.id`, `data.jobs`, `data.duplicates` |
| [Compare runs](#experiment-numbers) | `comsolq show FN8.2.1 --json` | `data.jobs[].id`, `data.jobs[].experiment` |
| [Wait or read mail](#wait-and-inbox) | `comsolq wait J142 --for 0s --json` or `comsolq inbox --json` | `code`, `data.messages` |
| [Change jobs](#set-move-pause-resume-stop-and-undo) | `set`, `move`, `pause`, `resume`, `stop`, `undo` | `message`, `undo`, sometimes `data.jobs` |
| [Inspect files](#files) | `comsolq files J142 --json` | `path`, `files[]` |
| [Copy or remove files](#fetch-and-clean) | `fetch`, `clean` | `data.files`, `data.bytes`, `data.notes` |
| [History and import](#timeline) | `comsolq timeline --json` or `timeline import` | `runs[]`, `total` or `message` |
| [Slot diagram](#timeline-slots) | `comsolq timeline --slots --json` | `schedule.lanes[]`, `active`, `rows`, `finished` |
| [Computers and helpers](#machine) | `comsolq machine --json` | `machines[]` |
| [Python environments](#python-environments) | `comsolq python --json` | `pythonVersion`, `pythonEnvironments` |
| [RAM and pressure](#recording) | `comsolq recording --json` | `current`, `memoryHistory` |
| [Local installation](#engine) | `engine log`, `start`, `stop`, `restart`, `install`, `uninstall` | `home`, `lines` or `message` |
| [Discover commands](#help-and-version) | `comsolq help --json`, `comsolq --version` | `help` or plain text |

## Launching the CLI

Run as the signed-in runner user. A new terminal can find an installed `comsolq` on `PATH`.
A GUI app or a process started before installation may need the absolute executable path.
Expand the home directory in the parent app.

| Platform | Default executable |
|---|---|
| Windows | `%USERPROFILE%\.comsol-runner\bin\comsolq.exe` |
| macOS | `$HOME/.comsol-runner/bin/comsolq` |

Pass an argument array and set the child's working directory to the project. Use separate
arguments for an option and its value. Shell quotes in examples keep one argument together.
Do not put those quotes into the argument value. No command asks for keyboard input.
Keep stdout and stderr separate. Read both, or inherit stderr, to avoid blocking on a full pipe.

This Python 3 example runs once and preserves a nonzero result. Use a timeout appropriate to
the command. Allow for setup, file transfers and any `wait --for` deadline. Use a streaming
reader for `watch` and `show --follow`.

```python
import json
import subprocess
from pathlib import Path

def query(*args, cwd, timeout=30):
    p = subprocess.run(
        ["comsolq", *args, "--json"], cwd=cwd, stdin=subprocess.DEVNULL,
        capture_output=True, encoding="utf-8", timeout=timeout,
    )
    try:
        result = json.loads(p.stdout)
    except json.JSONDecodeError as exc:
        raise RuntimeError((p.returncode, p.stderr, p.stdout[:200])) from exc
    return p.returncode, result

code, projects = query("progress", "--all-projects", "--eta", cwd=Path.cwd())
if code != 0:
    raise RuntimeError((code, projects))
for project in projects:
    print(project["project"], project["remaining"], project["etaStatus"])
```

### Identity and options

| Input | Meaning |
|---|---|
| `--json` | UTF-8 JSON on stdout. Add it to each invocation except `--version`. |
| `--as NAME` | Display name for the change. Session identity and permissions are separate. |
| `--mine` | On commands that accept it, select the current project root on this computer across sessions. Starting in the working directory, the CLI finds the nearest folder with `AGENTS.md` or `comsolq.toml`, then tries the nearest Git root, then the working directory. |
| `--project NAME` | Display name across folders and computers on this queue. Match the exact name. On `submit` this names the submission's project. Use at most one of `--mine` and `--project`. |
| `--any` | Allow changes outside the current project when authorized by the owner. This can broaden a cleanup. |
| `--dry-run` | Preview supported changes. A preview can still transfer inputs or perform COMSOL checks. See each command for the return type. |
| `COMSOLQ_HOME` | Local runner folder, normally `~/.comsol-runner`. Keep the same queue for related calls. Use a separate empty folder and a test engine for tests. |
| Session variables | First nonblank of `CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `WT_SESSION`, `TERM_SESSION_ID`. Without one, callers share the untagged inbox for that root on that computer. |
| `JOB` | `J141` for a single submission, `J142` for a batch, `J142.4` for one member. Keep IDs as case-sensitive strings, with positive numbers and no leading zeroes. |
| Duration | One integer followed by `s`, `m`, `h` or `d`, for example `10s`, `25m`, `4h`, `1d`. Only `--for` accepts zero. |

A helper forwards work to the same queue. Inputs and `fetch --to` belong to the calling computer.
Machine paths and job folders can be on a different computer. Use `fetch` to obtain local copies.
Keep CLI, helper and queue engine versions compatible. Ask the owner before running COMSOL on
another computer, including through automatic placement. `bridge` is internal transport.

## Responses and exit codes

Most calls write one JSON value and exit. Parse stdout **even on a nonzero exit**. A process
launch error, forced termination or broken pipe can leave no complete value. Keep the last
committed state and check the queue before retrying a change whose reply was lost.

| Shape | Commands and fields |
|---|---|
| Direct object | `list`, most `progress` queries, `projects NAME`, `files`, `timeline`, read-only settings, `engine` and `help`. Read fields at the root. |
| Array | `projects` without a name and `progress --all-projects`. An empty result is `[]`. |
| Report | `submit`, `again`, `measure`, `list --ended`, `show`, `wait`, `inbox`, job changes, `fetch`, `clean` and some machine operations. `message` is display text, `data` is command-specific, `code` is the result and `undo` is a change number or `null`. |
| Change acknowledgement | `{"message":"Resumed the queue.","undo":42}`. Save a non-null `undo` for `comsolq undo 42 --json`. Previews can have a different shape. |
| Error | `{"error":"Use a submission number such as J142 for --batch.","code":2}`. `error` is diagnostic text. `engine status` has its own offline object. |
| JSON Lines | `watch` and `show --follow`. Parse each newline-terminated object in order, including a possible final error. A pipe read can contain part of a line or several lines. |
| Exceptions | `--version` alone prints plain text. A successful `wait --wake` can produce no output. |

For example, an ordinary change can return a report like this.

```json
{"message":"Changed J142.4.","data":{"jobs":["J142.4"]},"code":0,"undo":812}
```

A session can receive extra top-level `messages` on object replies. Handle this separately from
`data.messages` in [wait and inbox](#wait-and-inbox). Previews, `help`, `engine`, `progress`,
`watch`, `timeline`, `wait` and `inbox` skip this extra delivery. Arrays stay arrays. A command
can mark delivered messages as read. Use `progress` and `watch` for passive monitoring.

| Process exit | Interpretation and action |
|---|---|
| 0 | Successful call. Inspect job states for the solve result. For example, `show` can succeed when the job failed. |
| 1 | `wait` reports a failure after all selected jobs ended, or `fetch` encountered a failed run. Inspect `show JOB --log` and any copy notes. |
| 2 | Invalid input, refused action or setup problem. Inspect `error` and recheck state. The `wait --wake` hook also uses 2 for a notification. |
| 3 | `wait` ended with at least one stopped or removed run and no failure, or `fetch` encountered a stopped run. Read the stop note. |
| 4 | Work remains or `wait` has an intermediate result. Check `data.pending`, `data.jobs` and messages. `fetch` can skip unfinished runs. |
| 5 | Cannot reach or talk to the engine. Check `engine status`, `engine log`, the helper link and version compatibility. |
| 6 | `wait` needs attention, for example a batch decision or a warning. Read `data.messages` before continuing. |

Use the process exit code for the overall call. Only some responses have `code`. Avoid parsing
English text or assuming JSON key order. Accept additional fields. Missing fields and `null` can
mean different things. In the tables, `?` after a type permits `null` and “optional” means the
key can be absent. Times are Unix seconds, possibly fractional, unless the field ends in `Ms`
or the table specifies otherwise. Convert seconds to milliseconds before using JavaScript `Date`.
Keep IDs, cursors and tokens as strings. Preserve large integer values when storing counts and
change numbers.

## Progress and ETA

```text
comsolq progress --json
comsolq progress --project fan-noise --eta --json
comsolq progress --all-projects --eta --json
comsolq progress --batch J142 --eta --json
```

Choose at most one scope. The default is the whole queue. `--all-projects` returns an array of
the same objects sorted by project name, including projects only in saved history. All entries
share one snapshot and `now`. `--batch` takes the original submission ID, including a single
job, and follows replacements for each member. An unknown project or batch, a member like
`J142.4` as the batch ID, or conflicting scopes returns 2.

This batch has one successful run, one failure, one run at 50% and one waiting run.

```json
{
  "now": 1790000000, "project": "fan-noise", "batch": "J142",
  "queuePaused": false, "percent": 37.5, "total": 4, "remaining": 2,
  "running": 1, "stopping": 0, "offline": 0, "waiting": 1, "paused": 0,
  "done": 1, "failed": 1, "stopped": 0,
  "etaStatus": "estimated", "remainingSeconds": 420, "estimatedFinishAt": 1790000420
}
```

| Field | Type | Meaning |
|---|---|---|
| `now` | number | Engine time for this snapshot or event. |
| `project` | string? | Display name of the scope. `null` for the whole queue. |
| `batch` | string, optional | Submission ID, only with `--batch`. |
| `queuePaused` | boolean | The whole queue is held. Running solves can continue. |
| `total` | integer | All counted runs, including the ended ones. Each batch member counts once. |
| `remaining` | integer | `running + stopping + offline + waiting + paused`. The five counts are disjoint. |
| `running`, `stopping` | integers | Active runs on connected machines, split by whether a stop is in progress. |
| `offline` | integer | Active runs whose machine is offline. Their last progress is retained. |
| `waiting`, `paused` | integers | Queued runs eligible for scheduling and individually held runs, respectively. A global pause alone does not move runs into `paused`. |
| `done`, `failed`, `stopped` | integers | Successful, failed and stopped runs. A removal before start counts as stopped. Their sum plus `remaining` equals `total`. |
| `percent` | number? | Equal-weight progress, rounded down to two decimals. `null` when `total` is zero. |

For `percent`, add 100 per successful run and the last percentage of each running, stopping or
offline run, then divide by `total`. All other runs contribute zero. The example gives
`(100 + 50) / 4 = 37.5`. Queue and project totals include saved history, previous runs and
imports. Batch totals use the latest members. A new job or a failure can lower the percentage.
For a successful batch require `total > 0`, `remaining == 0`, `failed == 0` and `stopped == 0`.

### Reading the estimate

`--eta` adds three fields to each object. Without it all three are absent. `etaStatus` is a
string, `remainingSeconds` is a whole number rounded up or `null`, and `estimatedFinishAt` is
the projected Unix time or `null`.

| `etaStatus` | `remainingSeconds` | `estimatedFinishAt` | Interpretation |
|---|---|---|---|
| `estimated` | seconds | time | Every remaining run has a projected end. |
| `provisional` | seconds | time | At least one projection depends on a fallback duration, initially ten minutes. |
| `unavailable` | `null` | `null` | Some work cannot be placed or timed, for example a held run or an offline solve. |
| `finished` | `0` | `null` | Nothing remains. Inspect failures and stops. |
| `empty` | `null` | `null` | No runs in this scope. |

The forecast uses the latest projected end, allowing parallel work. It considers priorities,
other projects, machine limits, current bookings and timing information. It assumes current
resources stay available and no new work arrives. It reserves nothing. Use a new `progress --eta`
query to refresh a timer. Watch events carry progress without estimates.

## Watch

```text
comsolq watch --json
comsolq watch --reconnect --json
comsolq watch --project fan-noise --reconnect --json
comsolq watch --after 0123456789abcdef0123456789abcdef --json
comsolq watch --project fan-noise --after 0123456789abcdef0123456789abcdef --json
```

Use one long-lived child for the whole queue, or add `--project NAME` for one exact name.
Replace the sample cursor with one received for the **same queue and filter**. To track one
batch, use the submission query in [progress](#progress-and-eta) when related events arrive.
`watch` accepts neither `--batch` nor `--eta`.

| Mode | Start | On connection loss |
|---|---|---|
| `watch --json` | Snapshot then updates, without a cursor. Changes can be combined for a slow reader. | Ends with exit 5 and an error object for a lost connection. Start a new watch for a fresh snapshot. |
| `watch --reconnect --json` | Snapshot with a cursor, then ordered updates. | Retries temporary failures, including an initially unavailable engine. Resumes after the last delivered position. |
| `watch --after CURSOR --json` | Enables reconnect. With a retained cursor, starts strictly **after** it. There can be no initial line until the next change. | Same retry behavior. Use this mode after the app or CLI process restarts. |

The queue saves changes even with no subscribers. Reconnect delays start at 250 ms and
double up to 5 seconds. A refusal or incompatible protocol needs attention. There are no
periodic stdout heartbeats or connection messages. An empty queue, an unchanged project or
a reconnect can all be silent. Use a separate `engine status --json` for a health check.
Changes to time, resource readings or ETA alone do not generate events. Stop and reap the
child to unsubscribe.

### Event format

These two objects are shown indented for readability. On stdout each occupies **one line**.
The project starts with one waiting run and the whole queue paused.

```json
{
  "type": "snapshot", "cursor": "0123456789abcdef0123456789abcdef",
  "progress": {
    "now": 1790000000, "project": "fan-noise", "queuePaused": true,
    "percent": 0, "total": 1, "remaining": 1, "running": 0, "stopping": 0,
    "offline": 0, "waiting": 1, "paused": 0, "done": 0, "failed": 0, "stopped": 0
  },
  "jobs": [{
    "id": "J141", "batch": null, "name": "TipSweep", "project": "fan-noise",
    "state": "waiting", "paused": false, "offline": false, "percent": 0,
    "stage": "", "step": {"word": "Frequency", "done": 0, "total": null},
    "machine": null, "priority": "medium", "start": null, "endedAt": null,
    "restartAfter": null, "why": "The queue is paused.", "warning": "", "error": ""
  }],
  "removed": []
}
```

While the app was disconnected, the run was individually paused. The app resumes with
`--project fan-noise --after 0123456789abcdef0123456789abcdef` and receives this change.

```json
{
  "type": "update", "cursor": "cafebabecafebabecafebabecafebabe", "replayed": true,
  "progress": {
    "now": 1790000020, "project": "fan-noise", "queuePaused": true,
    "percent": 0, "total": 1, "remaining": 1, "running": 0, "stopping": 0,
    "offline": 0, "waiting": 0, "paused": 1, "done": 0, "failed": 0, "stopped": 0
  },
  "jobs": [{
    "id": "J141", "batch": null, "name": "TipSweep", "project": "fan-noise",
    "state": "waiting", "paused": true, "offline": false, "percent": 0,
    "stage": "", "step": {"word": "Frequency", "done": 0, "total": null},
    "machine": null, "priority": "medium", "start": null, "endedAt": null,
    "restartAfter": null, "why": "Paused.", "warning": "", "error": ""
  }],
  "removed": []
}
```

| Field | Meaning and handling |
|---|---|
| `type` | `snapshot` replaces the **entire** live job map for the selected scope. `update` changes only the listed IDs. |
| `jobs` | Array of complete [status objects](#job-fields). Key by `id`. Insert or replace each row. Several runs can change at once. |
| `removed` | Array of ID strings to drop from the live map. A run can leave the recent list and still exist in history. |
| `progress` | Full [summary](#progress-and-eta) at the event time, without ETA. Replace it on every line, including when both arrays are empty. |
| `cursor` | Opaque string present in reconnect mode. Save it exactly. The current format is 32 hexadecimal characters. Never sort, increment or use a timestamp in its place. |
| `replayed` | Optional boolean. `true` marks saved events during catch-up. Treat absence as false. Apply both live and replayed events in arrival order. |
| `reset` | Optional string on a replacement snapshot. Handle both reasons below. |

### Reconnect and replay

1. Start with `--reconnect` if you have no local state. The first snapshot contains all live
   and recent jobs in scope. It starts the subscription at the current position.
2. Commit **jobs, progress and cursor together**. If processing fails, retain the last good
   checkpoint. If the local map was lost, discard its cursor and request a fresh snapshot.
3. Leave the child running through a temporary link failure. If the process exits, check its
   exit code and any error object. After fixing the problem, relaunch with `--after` and
   the last committed cursor. Use a new snapshot when changing filters.
4. The queue retains the last **4,096 events across all projects**. Filtered subscriptions
   share that limit. The cursor does not encode your filter. A busy unrelated project can
   shorten the time available for replay.

| Situation | Next step |
|---|---|
| `reset = "engineRestart"` | Apply retained earlier changes first. Replace the map with this snapshot and continue from its cursor. This snapshot may itself be replayed. |
| `reset = "cursorUnavailable"` | The cursor is outside the retained log or belongs to another queue. Record a possible gap, replace the map and save the new cursor. Use `list --ended` or `timeline` to reconcile completions. Intermediate transitions may be unrecoverable. |
| Invalid cursor format or unknown project at initial subscription | Exit 2. Fix the input. A malformed cursor does not request a reset. |
| Duplicate delivery after a crash | Replacing entries by ID and removing absent IDs is safe. For external notifications, store a unique key such as queue, filter, cursor and job ID with the pending notification in the same transaction. |

A watch follows published job status. It can group changes, and its live list has a recent
history limit. Do not assume one event per internal solver step or exactly-once side effects.

### Python subscriber with a saved cursor

Save as `watch_jobs.py` and run `python watch_jobs.py` for all jobs or
`python watch_jobs.py fan-noise` for one project. Use the same command after a restart.
Choose an app-owned data directory and a stable local queue label for each queue.
The example uses the current directory. Run one writer per scope and drain its output.
It uses its **own** SQLite file. It never opens the engine database.

```python
import json
import sqlite3
import subprocess
import sys
from contextlib import closing

def monitor(queue, project=None):
    scope = json.dumps([queue, project])
    args = ["comsolq", "watch", "--reconnect", "--json"]
    if project is not None:
        args.extend(["--project", project])

    with closing(sqlite3.connect("watch-cache.sqlite")) as db:
        db.execute("CREATE TABLE IF NOT EXISTS jobs "
                   "(scope TEXT, id TEXT, body TEXT, PRIMARY KEY(scope, id))")
        db.execute("CREATE TABLE IF NOT EXISTS position "
                   "(scope TEXT PRIMARY KEY, cursor TEXT, progress TEXT)")
        row = db.execute("SELECT cursor FROM position WHERE scope=?", (scope,)).fetchone()
        if row:
            args.extend(["--after", row[0]])

        with subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              encoding="utf-8") as child:
            try:
                for line in child.stdout:
                    if not line.endswith("\n"):
                        raise RuntimeError("Incomplete watch event")
                    event = json.loads(line)
                    if "error" in event:
                        raise RuntimeError((event["code"], event["error"]))
                    kind = event["type"]
                    if kind not in ("snapshot", "update"):
                        raise RuntimeError(f"Unknown event type {kind}")
                    if event.get("reset") == "cursorUnavailable":
                        print("Possible gap in job history", file=sys.stderr)
                    with db:
                        if kind == "snapshot":
                            db.execute("DELETE FROM jobs WHERE scope=?", (scope,))
                        db.executemany("INSERT OR REPLACE INTO jobs VALUES (?, ?, ?)",
                                       [(scope, j["id"], json.dumps(j)) for j in event["jobs"]])
                        db.executemany("DELETE FROM jobs WHERE scope=? AND id=?",
                                       [(scope, job) for job in event["removed"]])
                        db.execute("INSERT OR REPLACE INTO position VALUES (?, ?, ?)",
                                   (scope, event["cursor"], json.dumps(event["progress"])))
                    print(kind, event["progress"]["remaining"], flush=True)
                raise RuntimeError(f"Watch exited with code {child.wait()}")
            finally:
                if child.poll() is None:
                    child.terminate()

if __name__ == "__main__":
    monitor("local", sys.argv[1] if len(sys.argv) > 1 else None)
```

SQLite commits when the `with db` block succeeds and rolls back on an exception. The child
inherits stderr. The example stops on malformed output or a permanent error so a supervisor
can report it. A restart reads the last committed cursor. Repeated status changes for a run
overwrite its cached row. Keep a separate event table if you also need an audit trail.

## List

```text
comsolq --json
comsolq list --json
comsolq list --mine --state waiting --json
comsolq list --project fan-noise --state running --json
comsolq list --search J142.4 --json
```

Omitting the command selects `list`. Use `--state running|waiting|paused|done|failed|stopped`,
`--search TEXT` and either `--mine` or `--project NAME`. A matching member can bring back its
whole batch. `running` groups running and stopping work. For only running rows, filter the
returned `jobs` by `state == "running"`. For confirmed online activity also check the machine
or use the `offline` flag in a watch. There is no `--state offline` or `--state stopping`.

The JSON live list includes unfinished work and recent ends. The engine selects submissions
using the 60 most recent ends of current runs, keeping their siblings. The number of rows can
exceed 60. Use `list --ended` or `timeline` for history and `progress` for totals.

```json
{
  "now": 1790000000, "paused": false, "projects": ["fan-noise"], "batches": [],
  "jobs": [{
    "id": "J141", "batch": null, "name": "TipSweep", "project": "fan-noise",
    "agent": "owner", "file": "TipSweep.java", "params": [["length", "60 mm"]], "own": [],
    "state": "running", "paused": false, "priority": "medium", "order": 1,
    "keepModel": false, "set": {"machine": null, "cores": 4, "memory": 8, "gpu": "off"},
    "machine": "win", "cores": 4, "memory": 8, "gpu": false, "canUseGpu": true,
    "start": 1789999850, "end": 1790000150, "percent": 50,
    "step": {"word": "Frequency", "done": 4, "total": 8}, "stage": "",
    "inUse": {"cores": 3.7, "memory": 5.1}, "why": "", "error": "", "warning": "",
    "log": [], "endedAt": null, "toldAt": null
  }],
  "nextUp": []
}
```

| Root field | Meaning |
|---|---|
| `now`, `paused` | Queue time and the queue-wide pause flag. A job's `paused` flag is independent. |
| `projects` | Array of known project name strings. Can include names beyond the filtered job rows. |
| `batches` | Array of `{id, name}` for grouped submissions. Match `id` to `jobs[].batch`. |
| `jobs` | Array of live job records. Use IDs for lookup. Array indexes can change. |
| `nextUp` | Possible placements for a group of waiting runs. Each has run `id`, machine ID `machine`, integer `cores` and `memory` in GB, and boolean `gpu`. These reserve no resources. |

### Job fields

`list.jobs[]` and `watch.jobs[]` share the following fields, except where marked.

| Field | Type | Meaning |
|---|---|---|
| `id`, `batch` | string, string? | Run ID and parent submission ID. A single run has `batch: null`. |
| `runtime` | string | `python` or `comsol`. Replayed entries from an older engine can omit this field. |
| `experiment` | object, optional | [Experiment and display numbers](#experiment-numbers) shared across computers. |
| `name`, `project` | strings | Run title and displayed project name. |
| `state` | string | `waiting`, `running`, `stopping`, `done`, `failed` or `stopped`. The last three are terminal. |
| `paused` | boolean | This waiting job is held. Paused is a flag, with `state: "waiting"`. |
| `offline` | boolean, watch only | The machine of a running or stopping job is disconnected. Its last values can be stale. |
| `percent` | integer | Last run progress from 0 to 100. Use `state` to detect success. |
| `stage` | string | Display text for the current phase, sometimes empty. |
| `step` | object | `word` names the unit, `done` counts completed steps and `total` is an integer or `null` when unknown. |
| `machine` | string? | ID where the job runs or ran. Waiting jobs can have a requested target instead. |
| `priority` | string | `cutoff`, `high`, `medium` or `low`, highest first. |
| `start`, `endedAt` | numbers? | Actual start and end. A removed job can end without starting. |
| `restartAfter` | string? | Cutoff run ID that must finish before this job restarts. May be absent in `list`. |
| `why`, `warning`, `error` | strings | Scheduling or stop explanation, current warning and failure text. Empty strings mean no text. |

When a run cannot start, `why` gives one short reason. The optional `holds` array in
`list`, `watch`, ordinary `show` and change previews gives the reasons for each eligible
computer and CPU or GPU choice, with the main reason first. A fixed target excludes
other computers. An offline computer has no capacity readings.

| Hold field | Meaning |
|---|---|
| `machine`, `gpu` | Computer ID and whether this option uses the GPU. A computer-wide reason appears once. |
| `reason` | `coreLimit`, `memoryLimit`, `cores`, `memory`, `commit`, `commitUnavailable`, `gpuMemory`, `gpuBusy`, `disk`, `pressure`, `offline`, `helper`, `paused`, `noComsol`, `python`, `gpuDisabled`, `gpuUnavailable`, `gpuFailed`, `experimentBusy` or `noRoom`. A helper reason includes its `state`. A Python reason includes `detail` about the environment. `experimentBusy` means the same experiment is already booked on that computer. |
| `required`, `available` | When known, counts for cores and GPU slots, otherwise GB. `pressure` compares the free RAM reserve to free RAM. `commit` measures memory Windows can reserve. Watch readings are from the last status event. |
| `limit` | For `coreLimit` and `memoryLimit`, the maximum cores or GB allowed even when idle. `available` still gives current room. |
| `blockingJob` | Optional ID of the run holding the GPU. |

The full `list` job and the `plan` rows of change previews also have these fields.

| Field | Meaning |
|---|---|
| `agent`, `file` | Submitter label and input file name. |
| `attempts` | Number of recorded attempts. |
| `params`, `own` | Arrays of `[name, displayValue]` pairs. `own` contains differences within the batch, possibly including `file`. Display values can show `60 mm` for `60[mm]`. Use `show` for the original parameter object. |
| `order` | Integer position within the priority group. |
| `keepModel` | Boolean for keeping the solved model, or `null` if inapplicable. |
| `set` | Requested `machine` ID, integer `cores`, integer `memory` in GB and `gpu` (`on` or `off`). A `null` member means automatic selection. |
| `cores`, `memory` | Booked cores and RAM in GB, each nullable until assigned. |
| `gpu`, `canUseGpu` | Whether the assignment uses a GPU and whether the run supports it. |
| `end` | Estimated end while active or recorded end after completion, possibly `null`. Use `endedAt` to test for an actual end. |
| `inUse` | Current usage as fractional `cores` and `memory` in GB, or `null`. |
| `log` | Array of recent log strings, possibly empty. Request a log tail with `show --log`. |
| `toldAt` | Time the end notice was delivered, or `null`. |

## History and show

```text
comsolq list --ended --last 1d --mine --json
comsolq list --ended --project fan-noise --state failed --search TipSweep --json
comsolq show J142 --json
comsolq show J142.4 --log --lines 80 --json
comsolq show J141 J142.4 --follow --json
```

Both `list --ended` and `show` return a [report](#responses-and-exit-codes) with `data.jobs[]`.
`--last` applies to `--ended` only. History selects submissions by latest end, newest first.
A matching batch can include members still in progress. Use `endedAt != null` to keep only
ended runs. Searching for an exact replaced run ID can also reveal its original history.
`show` follows replacements and works after a job has left the live list.

Here is one `data.jobs[]` item from `list --ended`.

```json
{
  "id": "J142.4", "name": "TipSweep", "project": "fan-noise", "file": "TipSweep.java",
  "agent": "owner", "state": "done", "priority": "medium", "params": {"length": "60[mm]"},
  "endedAt": 1790000000, "error": null, "detail": null, "note": null,
  "machine": "win", "start": 1789999700, "cores": 4, "memory": 8, "peakMemory": 5.7
}
```

| Fields | Meaning |
|---|---|
| `id`, `name`, `project`, `file`, `agent`, `state`, `priority` | Run identity, input, sender and status as in [job fields](#job-fields). |
| `params` | Object of original parameter names and values. |
| `runtime`, `python` | `runtime` is `comsol` or `python`. Python jobs include a `python` object with `environment` (name), `requires`, `inputs` and `outputs` (arrays of strings). Read a caller's seed ID from `params.seed_id` if supplied. |
| `machine`, `start`, `endedAt`, `cores`, `memory`, `peakMemory` | Machine ID, times, cores, booked and peak RAM in GB. Unavailable values are `null`. |
| `retries`, `retriesUsed` | Failure retry limit and number already queued, across all computers. Cutoff and connection recovery are excluded. |
| `requestedMemory`, `initialMemory` | User RAM choice (null for Auto) and booking at launch (unknown for old attempts). |
| `inUse.memory`, `inUse.commit` | Live working set and private Commit in GiB when available. |
| `peakCommit`, `commitCap` | Windows peak and last measured job cap in GiB, null when unavailable. |
| `cpuSeconds` | Python only. Total user and kernel CPU seconds for the displayed attempt. This can exceed elapsed time when multiple cores run. It is `null` until the worker reports exit counters and can remain `null` after recovery. |
| `error`, `detail`, `note` | Failure title, failure detail or phase, and caller's stop note. Each can be `null`. |
| All `show` calls | Add `stage` (phase string), `percent` and `step` with nullable `done` and `total`. This step object has no `word`. |
| Ordinary `show` | Adds `why` and `memoryFrom` (reason for the booking), each nullable. Live records can add `editState` for guarded edits, `holds`, `set`, `keepModel`, `paused`, `end`, `gpu`, `inUse` and `restartAfter`. Older history can omit these. |
| One resolved run, without `--follow` | Also includes `folder` (path), `files` (path and state strings), `warnings` (active warning strings) and `events` (up to 20 recent change descriptions). Use `files JOB` for structured files. |
| `--log [--lines N]` | Adds `log` as an array of strings for a single run or just failed runs in a multi-run selection. Positive `N` defaults to 40 per log. File headings can add lines. |

`show --follow` writes a series of reports when state, stage or the displayed 10% band
changes. Intermediate reports have `code: 4`. The final report has `code: 0` when all runs
end, including failures. Inspect each `state`. This mode excludes log options, does not
resume across disconnects and has no cursor. Use [watch](#watch) for replay.

## Projects

```text
comsolq projects --json
comsolq projects fan-noise --json
```

Use these calls to reproduce the Projects page. For numeric totals, percent or time left use
[progress](#progress-and-eta). Without a name, the result is an array.

```json
[{"name":"fan-noise","hue":0,"summary":"2 queued","issue":""}]
```

`name` is the project name, `hue` is a numeric palette index, `summary` is display text and
`issue` is the current issue text or an empty string. With an exact name the result is one
object. An unknown name returns 2. The following example shortens the arrays.

```json
{
  "name": "fan-noise", "hue": 0, "about": "1 job folder · 3 files", "mode": "all",
  "counts": [{"label": "Queued", "value": "2", "look": "waiting"}],
  "runs": [{
    "id": "J142", "badge": "J142", "name": "TipSweep", "hue": 0,
    "machine": "Any computer", "cpu": "4", "priority": "Mid", "priorityHue": 0,
    "status": "Queued", "look": "waiting", "elapsed": "—",
    "about": "J142 · TipSweep.java · fan-noise · owner"
  }],
  "more": "",
  "storage": {
    "about": "1 job folder · 3 files", "total": "17.8 KB",
    "parts": [{"label": "Original", "size": "5.9 KB", "fraction": 0.33, "hue": 0}]
  }
}
```

| Field | Meaning |
|---|---|
| `name`, `hue`, `about`, `mode` | Project, palette index, description and current view mode (the CLI starts in `all`). |
| `counts[]` | `label` and `value` are display strings. `look` is the status category. |
| `runs[]` | Visible rows can group a batch. `id` identifies the row, `badge` is its short label, `name` is its title and `about` is the description. |
| Run display fields | `machine`, `cpu`, `priority`, `status` and `elapsed` are formatted strings. `look` is the status category. `hue` and `priorityHue` select colors. |
| `more` | Additional rows notice, empty when none. |
| `storage` | `about` describes the folders and files, `total` is formatted size. Each `parts[]` entry has `label`, formatted `size`, numeric share `fraction` from 0 to 1 and `hue`. |

## Measure

```text
comsolq measure --unknowns 500000 --kind sweep --json
comsolq measure TipSweep.java "length=60[mm]" --dry-run --json
comsolq measure plate.mph --study std1 --json
```

Use the first form for a table estimate without launching COMSOL. Supply a positive integer
and one of `sweep`, `load` or `eigen`. Here is the report's `data` with rounded sample values.

```json
{
  "kind": "sweep", "unknowns": 500000, "compact": 17.5, "thin": 6.9, "section": 2.52,
  "memory": 23, "source": "from standard cases plus 30%"
}
```

For one script or model, add optional `name=value` arguments and a model's `--study TAG`.
A fresh probe needs two free cores and 4 GB on the queue computer. It can return 2 if there
is no room. Check `machine --json` before retrying. The probe can start solver work before it
finds the size. Allow up to ten minutes plus input preparation. Here is a file report's `data`.

```json
{
  "file": "TipSweep.java", "kind": "sweep", "study": null, "params": [["length","60[mm]"]],
  "dryRun": false,
  "limits": {"cores": 2, "memoryMb": 4096, "timeoutSeconds": 600, "gpu": false, "hardCap": true},
  "measurement": "mesh", "elements": 582, "seconds": 0.9, "solverWorkSeen": false,
  "unknowns": 3402, "memory": 3, "source": "from standard cases plus 30%"
}
```

| Field in `data` | Meaning |
|---|---|
| `kind`, `unknowns` | Model type and number of unknowns used for sizing. |
| `compact`, `thin`, `section` | Table estimates in GB for a compact part, a thin part and a 2D section. |
| `memory`, `source` | Recommended RAM booking in whole GB and explanation of the calculation. |
| `file`, `study`, `params`, `dryRun` | Input name, study tag or `null`, parameter pairs and preview flag. |
| `limits` | Probe `cores`, `memoryMb`, `timeoutSeconds`, GPU use `gpu` and whether a hard memory cap applies (`hardCap`). |
| `measurement` | `history` reused prior data, `mesh` measured the file, `preview` planned a probe. A preview without a measurement omits `unknowns`, `memory` and `source`. |
| `elements`, `seconds`, `solverWorkSeen` | Fresh probe only. Mesh element count when known, probe duration and whether solver activity was observed. |

## Experiment numbers

Keep `id` as the job key for controls, filenames and joins. Group runs by `experiment.id`
and show `experiment.displayId` when present. Fall back to the J number for old jobs.
Repeated runs on the same computer may share a display ID. The suffix records the actual
computer, so do not derive it from the submitting host or the requested target.

```text
comsolq project register --code FN --name fan-noise --json
comsolq machine win --code W --dry-run --json
comsolq submit TipSweep.java --project-code FN --round 8 --task 2 --set 1 --machine win --dry-run --json
comsolq list --project-code FN --round 8 --json
comsolq list --ended --experiment FN8.2 --json
comsolq show FN8.2.1-W --json
comsolq project link J142.4 --experiment FN8.2.1 --dry-run --json
```

See [project configuration and sweeps](commands.md#project) for `comsolq.toml`, stable keys
and pairing. Registration returns `data.code` and `data.name`. A machine code change returns
`data.id` and `data.code`. Either can be previewed with `--dry-run`. Use `comsolq project list --json`
for the `projectCodes` map from code to name. Linking an old job returns `data.id`,
`data.displayId`, `data.experiment` and `data.dryRun`.

Numbered jobs in the list, watch, history, show and timeline can include this `experiment` object.

```json
{
  "id": "FN8.2.1", "displayId": "FN8.2.1-W",
  "projectCode": "FN", "round": 8, "task": 2, "parameterSet": 1,
  "taskKey": "blade", "parameterKey": "fine", "machineCode": "W"
}
```

- Keys can be null. Round, task and parameter set are positive integers. Sort them numerically.
  Without an assigned solve, `machineCode` is null and `displayId` equals the base ID.
- For `list` and `list --ended`, choose `--experiment` or `--project-code` with optional
  nested `--round`, `--task`, `--set`. Leave out `--search` when using these filters.
  Selectors can name a project, round, task, set or
  device-specific run. `show` accepts selectors and can return several jobs, including
  earlier runs of a repeated experiment. An ordinary J selection still follows replacements.
  For numbered jobs, `show` and `list --ended` also include `displayId`, `machineCode` and
  `attempt` on the job. The last two may be null before a solve.
- `submit` and `again` keep their existing J arrays. When present, `data.experiments[]`
  gives `id` (the J number), `displayId`, `experiment` and `askedMachine` for numbered
  members, including duplicates. Join by `id`. The expansion order is file, CSV row,
  `--each` combination, then computer. Each `--new-round` request allocates one round
  across the batch. Check the queue after a lost reply before requesting another round.
- A folder's `experiments` and a fetch report's `data.experiments` map full J numbers to
  experiment objects. A fetch writes `experiment.json` with `id` (the J number), `displayId`
  and `experiment` beside the copied outputs, under the member folder for a batch. The
  same overwrite rules apply as for results. Use these fields when generating reports.

## Submit and again

Examples use the [sample script](TipSweep.java). Replace input and job names with your own.
Submitting or rerunning can start real work. Use `--dry-run` to inspect the proposed queue first.

Use regular files on local storage. Avoid hard links, symbolic links and directory junctions.
Keep source files stable until the CLI replies. For `submit` and file-based `measure`, the local
engine or helper copies all inputs, including declared modules and any `--runs` table, before
queueing a check or transfer. Later edits do not change the queued copy. A full queue returns
`Too many pending checks or transfers. Try again shortly.` Retry that refusal after a delay.
If the connection drops without a reply, check existing jobs before resubmitting. Disconnecting
does not cancel an accepted request.

```text
comsolq submit TipSweep.java "length=60[mm]" --machine win --dry-run --json
comsolq submit TipSweep.java --project fan-noise --name "Tip sweep" --each "length=60[mm],70[mm]" --machine win --json
comsolq submit plate.mph --study std1 --runs plan.csv --tell each --dry-run --json
comsolq submit A.java B.java --cores 4 --memory 8 --gpu off --dry-run --json
comsolq submit solve.py seed_id=S001 --output result.json --request-id fan-S001 --dry-run --json
comsolq again J142.4 --machine win --priority medium --dry-run --json
```

| Argument | Meaning |
|---|---|
| One or more `.java` or `.mph` files, or [Python scripts](python.md) in a separate submission | Inputs are checked and copied at submission. Multiple files or parameter combinations form a batch of up to 10,000 runs. Parameters must work for every file. |
| `--python NAME`, `--requires numpy,scipy` | Choose a [registered environment](#python-environments) and require installed distributions by name. |
| `--input FILE`, `--output PATTERN` | Repeat each option as needed. Include Python modules and data beside the script. Declare at least one output here or in the script. |
| `--request-id KEY` | Give this submission a stable key in the originating project. Reuse it only for an identical retry. |
| `name=value` | Fixed parameter, one argument per pair. Quote values containing brackets in the shell. |
| `--each name=a,b` | Repeat for a Cartesian product. The last parameter varies fastest within each CSV row, file by file. |
| `--runs CSV` | Parameter names in the first row and one set of values per following row. |
| `--study TAG` | Select a study for a model with multiple studies. |
| `--name TITLE`, `--project NAME` | Display title and project. Defaults come from the inputs and project folder. Use a single-line project name without a path. |
| `--tell end\|first\|each` | Send the final notice only (default), also the first result, or progress after each run. |
| `--again` | On `submit`, request another run of otherwise duplicate work. Use deliberately after checking existing jobs. |
| `--priority`, `--cores`, `--memory`, `--gpu`, `--machine`, `--retries`, `--keep-model` | Shared [job settings](#set-move-pause-resume-stop-and-undo) for `submit`, `again` and `set`. |

```json
{
  "message": "J142 submitted: Tip sweep, 2 runs, project fan-noise.",
  "data": {
    "id": "J142", "jobs": ["J142.1", "J142.2"], "duplicates": [],
    "project": "fan-noise", "name": "Tip sweep", "dryRun": false
  },
  "code": 0, "undo": null
}
```

| Field in `data` | Meaning |
|---|---|
| `id` | For new work, save the submission ID for `show`, `wait`, `progress --batch` and `fetch`. For all-duplicate input it can be a matching run ID, a whole batch ID or `null`. |
| `jobs` | Newly submitted run ID strings, or proposed IDs in a preview. Preview IDs are not reserved. |
| `duplicates` | Existing run IDs that matched. A partial duplicate submits only new work. Track existing IDs separately. |
| `requestId` | Echo of a supplied request key. Store it alongside the entire reply, including duplicate IDs. |
| `project`, `name`, `dryRun` | Display project, title and preview flag. These can be absent for an entirely duplicate request. |
| `plan` | Optional preview of the waiting queue, using [list job objects](#job-fields). It can include other jobs. |

For an all-duplicate request, check `duplicates` even on exit 0. For instance, a match across
two separate submissions can give `{"id":null,"jobs":[],"duplicates":["J141","J151"]}`.
A single matching member can give `"id":"J142.4"`. Use `wait J142.4` for that run or
`progress --batch J142` for its whole batch. Avoid resubmitting a timed-out request with
`--again` before checking the queue.

**Lost reply.** Persist the key and inputs before sending `submit`. Use 1 to 128 bytes without
whitespace or control characters. Keys are scoped to the originating project root. Include a
client or experiment prefix if several producers use the same checkout. A preview consumes no
key. Repeat the original submission from that root, including the same files, parameters, options
and `--again` flag if used. A matching key and request return the stored reply. A conflicting
request is refused. Read `show` for current state because a saved reply describes the original
submission. A new key still goes through ordinary duplicate checks.

`again JOB ...` creates new work from the original inputs and parameters. It stops a running
selection first and starts the replacement from the beginning. Store the **new** IDs. Keep
different project names and roots in separate requests.

| If `again J142.4` creates `J151` | Behavior |
|---|---|
| `show`, `wait`, `fetch`, plain `set`, `move`, `pause`, `resume` | Follow the replacement. `progress --batch J142` also counts the replacement. |
| `set --expect` | Rejects a replaced run. Read the current run before trying again. |
| `stop`, `again` | Require current IDs. An old member ID or batch containing a replaced run can be refused. |
| `files`, `clean` | Refer to actual folders. `J142` and `J151` have separate files. |

## Wait and inbox

```text
comsolq wait J141 J142 --for 25m --json
comsolq wait J142.4 --for 0s --json
comsolq wait --for 10s --json
comsolq inbox --json
comsolq inbox --all --json
comsolq wait --wake --json
```

`wait` returns **one** report. Specify IDs to wait across sessions or machines. With no IDs
it covers the current session's active work and unread mail in this project. `--for 0s` asks
once. Without a time limit it can keep waiting even in a session with no active jobs.

```json
{
  "message": "J142.4 waiting The queue is paused.",
  "data": {
    "pending": true,
    "jobs": [{
      "id": "J142.4", "state": "waiting", "endedAt": null, "error": null, "note": null,
      "paused": false, "why": null, "params": {"length": "60[mm]"},
      "files": 0, "warnings": [], "start": null
    }],
    "messages": []
  },
  "code": 4, "undo": null
}
```

| Field in `data` | Meaning |
|---|---|
| `pending` | True when the command would keep waiting for news. False can also mean an intermediate message, warning or question. Inspect `code`. |
| `jobs[]` | Selected runs. `id`, `runtime`, `state`, nullable `start` and `endedAt`, nullable `error` and `note`, `paused`, nullable pause reason `why` and original `params` object. |
| `jobs[].files`, `jobs[].warnings` | Number of ready result files and array of warning titles for the run. |
| `messages[]` | Notifications delivered with this result. `inbox` returns a report containing only this array inside `data`. |

A positive `--for` covers the entire call. After a pending reply, ordinary `wait` can reconnect
and query current status. At the deadline it may return the last pending reply (4), possibly
stale. An initial connection failure or no status by the deadline can return 5. A first or
per-run notification can return 4 before the deadline. Call `wait` again for the final result.
Handle 6 before continuing. Use [watch](#watch) for replay of individual changes.

### Messages

Here is an example `inbox` response.

```json
{
  "message": "J142.1 done. 1 of 2 ended.",
  "data": {"messages": [{
    "id": 37, "submission": "J142", "kind": "progress", "text": "J142.1 done. 1 of 2 ended.",
    "read": false, "sent": false, "own": true
  }]},
  "code": 0, "undo": null
}
```

| Message field | Meaning |
|---|---|
| `id`, `submission` | Integer message ID and string submission ID. These are independent of watch cursors. |
| `kind` | `progress` for a requested intermediate result, `ended` for completion, `warning` for a warning or `decision` for a question. |
| `text` | Display text, possibly multiple lines. |
| `read`, `sent` | Whether it was marked read or sent at query time, before this delivery is acknowledged. |
| `own` | The session and project root match the original submission. |

`inbox` selects unread messages. `--all` also includes those read in the last seven days.
An active wait reserves its own messages. A failed delivery receipt can cause redelivery.
Deduplicate by queue and message ID. See [inbox rules](commands.md#inbox) for session handoff.

`wait --wake` is a special Claude Code hook. Use it alone, without job IDs or `--for`. Exit 0
is silent even with `--json`. A notification returns 2 and a report with `data.pending` and
`data.messages`. Read the full mail with `inbox`. The hook does not retry a lost connection.

## Set, move, pause, resume, stop and undo

Use job IDs for selected work. Omitting all IDs from `pause` or `resume` changes the entire
queue. Guard against an empty selection in the calling app. Examples below preview changes.

```text
comsolq set J142.4 --priority high --cores 4 --memory 8 --gpu off --machine win --dry-run --json
comsolq set J142 --cores auto --memory auto --gpu auto --machine auto --keep-model off --dry-run --json
comsolq move J142.4 --before J145 --priority medium --dry-run --json
comsolq pause J142.4 --dry-run --json
comsolq resume J142.4 --dry-run --json
comsolq pause --dry-run --json
comsolq resume --dry-run --json
comsolq stop J142.4 --waiting-only --note "Change the input" --dry-run --json
comsolq stop --mine --dry-run --json
comsolq undo 812 --dry-run --json
```

| Job setting | Meaning |
|---|---|
| `--priority cutoff\|high\|medium\|low` | Default on submission is `medium`. `cutoff` can interrupt lower-priority runs. Interrupted work restarts from scratch under the same ID. |
| `--cores N`, `--memory GB` | Positive whole numbers for cores and RAM, or `auto` to clear the choice. |
| `--retries N` | Number of automatic retries after the initial attempt. Zero disables retries. Each job snapshots the queue default (initially one). Read or change it with [retries](commands.md#retries). |
| `--machine NAME` | Choose a computer, or `auto` for any eligible one. Use `machine` to get current IDs. |
| `--gpu on\|off\|auto` | Require GPU, forbid GPU or let the engine decide. |
| `--keep-model [on\|off]` | Flag alone means on. Request the solved model up to 1 GB, or use `off` to clear. |

| Command | Selection and effect |
|---|---|
| `set JOB ...` | At least one setting is required. Change waiting members of a batch. A running job keeps its allocation. Model retention can change until it ends. |
| `set JOB ... --expect JSON` | Pass an array of `editState` objects from ordinary `show --json` in the same order as the exact run IDs. For example, extract `[.data.jobs[].editState]` with jq. For `--machine`, use an exact ID from `machine --json` or `auto`. A replacement, change of state or eligibility, stale setting being edited or intervening attempt rejects the whole group, even if the job is waiting again. Read the current values and review the change before retrying. |
| `move JOB ...` | Keep selected waiting jobs together. Supply exactly one of `--first`, `--last`, `--before JOB`, `--after JOB`. Optional `--machine` and `--priority`. Priority must fit the new neighbors. |
| `pause JOB ...`, `resume JOB ...` | Hold waiting jobs or release them. A running solve continues. |
| `pause`, `resume` | Owner control for starting new jobs across the queue. Existing solves continue. |
| `stop JOB ...` or `stop --mine` | Remove waiting jobs, request a COMSOL stop or terminate Python. Python has no automatic checkpoint. `--mine` includes other sessions at this project root. |
| Stop options | `--waiting-only` refuses if the selection is no longer entirely waiting. `--kill` requests immediate termination without preserving partial work. `--note TEXT` explains the stop to the submitter. |
| `undo NUMBER` | Reverse the change with that `undo` number if still possible. Queue edits can become irreversible when jobs start. A clean can be restored as a whole for ten minutes. |

Selected-job changes return a [report](#responses-and-exit-codes). `data.jobs` is an array of
affected ID strings, possibly empty. A preview may add `data.plan` with waiting [job records](#job-fields).
A successful stop request can leave a run in `stopping`. Check `show` or `wait` for the final state.

Queue-wide pause and resume, and `undo`, return `{message, undo}`. Queue-wide previews instead
return `message`, the requested `paused` setting and `changed: false`. Remove `--dry-run` only
after checking the selection and consequences.

## Files

```text
comsolq files --json
comsolq files --mine --older 30d --sort model --json
comsolq files --project fan-noise --search tip.csv --json
comsolq files J142 --json
```

`--older` selects closed folders older than the given duration. `--search` can match folder
metadata or paths. `--sort` accepts `newest`, `name`, `all` or one file kind. A folder ID
takes the place of all list filters. For a batch, use the parent submission ID.

```json
{
  "now": 1790000000,
  "folders": [{
    "id": "J142", "name": "TipSweep", "project": "fan-noise", "agent": "owner",
    "path": "D:\\jobs\\J142", "runs": 2, "files": 19, "open": false, "endedAt": 1789999800,
    "sizes": {"original": 0.01, "results": 1.2, "model": 0, "logs": 0.4, "other": 0.03},
    "unfetched": true, "unfetchedCount": 4
  }]
}
```

| Folder field | Meaning |
|---|---|
| `id`, `name`, `project`, `agent`, `path` | Submission ID, title, displayed project, submitter and stored directory path. Root `now` is the queue time. |
| `runs`, `files` | Number of runs and files in the folder. |
| `open`, `endedAt` | At least one unfinished run, and latest end time (0 when none has ended). Use `open` when deciding if cleanup is possible. |
| `sizes` | MB by kind. `original` holds inputs, `results` holds outputs, `model` holds saved or partial models, `logs` holds logs and usage, `other` holds remaining files. |
| `unfetched`, `unfetchedCount` | Whether uncopied results remain and how many. |

With a folder ID, the result has `folder` (ID), `path` and a `files` array. Here is a shortened
example. Each file's `category` is its kind, `name` is relative to the category directory, `mb`
is its size in MB and `unfetched` flags an uncopied result. `createdAt` and `modifiedAt` can be
`null` when timestamps are unavailable.

```json
{
  "folder": "J142", "path": "D:\\jobs\\J142",
  "files": [{
    "category": "logs", "name": "J142.4/runner.log", "mb": 0.01,
    "unfetched": false, "createdAt": 1789999700, "modifiedAt": 1789999800
  }]
}
```

## Fetch and clean

```text
comsolq fetch J142 --to results/tip --json
comsolq fetch J141 J142.4 results model --to results/tip --replace --dry-run --json
comsolq clean J142 model other --dry-run --json
comsolq clean --older 30d logs --dry-run --json
comsolq clean --file J142/logs/J142.4/runner.log --dry-run --json
comsolq clean --file J142/logs/J142.4/runner.log --preview TOKEN --json
```

`fetch JOB ... [KIND ...] --to DIR` copies results by default. Specify one or more kinds from
[sizes](#files), or `all`. Use a destination in the caller's project outside runner and job
folders. Different existing contents block the copy unless `--replace` allows overwriting.
Batch outputs are grouped by run with a `runs.csv` index. Unfinished work can be skipped.
For a failed or stopped run, name its run ID explicitly to copy available files, such as
`model` for a partial solve. Even exits 1, 3 and 4 can include useful copied files.

Both commands return a report. Here is an example cleanup preview with an illustrative token.

```json
{
  "message": "Would delete 1 file.",
  "data": {
    "files": ["J142/logs/J142.4/runner.log"], "bytes": 10486, "notes": [], "dryRun": true,
    "preview": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
  },
  "code": 0, "undo": null
}
```

| Field in `data` | Meaning |
|---|---|
| `files` | Selected source paths as strings. These are relative to the runner's job storage. |
| `bytes` | Total selected bytes, including previews. |
| `notes` | Array of explanations, including skips and unfinished runs. Inspect it even on exit 0. |
| `dryRun` | True for a preview. |
| `preview` | Opaque confirmation token for a cleanup preview. Use the actual returned value. |

**Cleanup can delete files.** Use this sequence for an app that exposes cleanup.

1. Choose explicit jobs and kinds, `--older DURATION` and kinds, or repeated `--file PATH`.
   For an exact path join `folder`, `category` and `name` from `files JOB` with forward slashes.
   Keep any run subdirectory. Exact paths cannot be combined with jobs, kinds or age.
2. Add `--dry-run`. Review `files`, `bytes` and `notes` with the owner. Unfinished folders are
   protected. Results stay protected until fetched unless `--unfetched` explicitly includes
   them. `--older` normally covers the current project root. Take care with `--any`.
3. Repeat the same selection in the same order, replacing `--dry-run` with `--preview` and
   `data.preview`. Exact paths require this step. For job and age selections, the CLI can
   delete immediately without a token. A changed selection or file invalidates the token.
4. Save the top-level `undo` if returned. Restoring a cleanup is possible for ten minutes.
   Job history remains. Removing original inputs can restrict future reruns.

## Timeline

```text
comsolq timeline --json
comsolq timeline import runs.json --source "Other queue" --json
```

Save the first command's **complete stdout as UTF-8** for import. A parent app can write
the captured bytes directly to `runs.json`. The object contains `total` (number of ended
runs) and `runs` (all records, newest first). History includes replaced jobs and interruptions.

```json
{
  "total": 1,
  "runs": [{
    "source": "", "id": "J141", "name": "TipSweep", "project": "fan-noise",
    "machine": "win", "machineName": "Windows", "machineCores": 16, "system": "Windows",
    "priority": "medium", "cores": 4, "startMs": 1789999700000, "endMs": 1790000000000,
    "state": "done", "replay": false
  }]
}
```

| Run field | Meaning |
|---|---|
| `source`, `id` | Use the pair as the history key. Local source is empty. Interrupted attempts use `Attempt N`. Imported runs use their source label, possibly with an attempt suffix. |
| `name`, `project` | Run title and displayed project. |
| `machine`, `machineName` | Machine ID and display name. An unassigned run can have an empty ID. |
| `machineCores`, `system`, `priority` | Optional physical core count, operating system and recorded priority. |
| `cores` | Booked core count, `null` when unassigned. |
| `startMs`, `endMs` | Start and end in **Unix milliseconds**. Start can be `null` if the run never started. |
| `state` | Terminal status. |
| `replay` | True for a test run using the solver stand-in. Independent of `watch.replayed`. |

Import is for the owner on the queue computer. Use a distinct case-sensitive source label
of 1 to 64 characters and reuse it for later exports of that queue. Avoid the reserved
`Attempt N` and ` · Attempt N` suffix forms. Import accepts the original export schema,
including its total. It copies only that queue's own history and interruptions. Repeating an
import can fill in missing metadata. Conflicts refuse the import. It adds no jobs, machines or
files. It returns `{message, undo}` and has no `--dry-run`. See [import rules](commands.md#timeline).

## Timeline slots

```text
comsolq timeline --slots --json
comsolq timeline --slots --span 60 --compress-idle --lane-height win=128 --json
comsolq timeline --slots --span 5 --earlier --json
comsolq timeline --slots --focus 0.5 --zoom 2 --at 0.25 --later --json
```

`--slots` requires `--json`. It returns a Queen page view for drawing a schedule. Use the
[plain timeline](#timeline) for exact timestamps and export. Each request starts a fresh view.

| Option | Effect on this response |
|---|---|
| `--span MINUTES` | `0` fits all history (default). Other accepted values are `1`, `5`, `15`, `30`, `60`, `120`, `240`, `480` and `1440`. |
| `--compress-idle` | Compress intervals when every machine was idle. Read `schedule.gaps` for the omitted time. |
| `--lane-height ID=PIXELS` | Set a lane's plot height in positive whole pixels. Repeat per lane. Use IDs from `schedule.lanes`. |
| `--focus FRACTION` | Center on a position in 0 to 1 and reduce duration to a quarter. Repeat to focus further. |
| `--zoom STEPS`, `--at FRACTION` | Each positive step halves the duration, each negative step doubles it. `--at` anchors a nonzero zoom to a position in 0 to 1. |
| `--earlier` or `--later` | Pan in one direction after focus and zoom. |

This excerpt shows where to read the core counts, rows and placements. Other view fields
are omitted here. Widths and positions are fractions within their own column.

```json
{
  "paused": false,
  "counts": [{"look":"running","jobs":1,"word":"running","picked":false}],
  "spans": [{"minutes":60,"choice":{"name":"1 hour","picked":true}}],
  "active": [{"id":"J141","status":"Running","look":"running"}],
  "rows": [], "finished": [],
  "schedule": {
    "now": 1, "showNow": true, "live": true, "compressIdle": false,
    "lanes": [{
      "id": "win", "name": "Windows", "rows": 1, "coreUsage": "4 / 16 cores",
      "clips": [{"key":"J141/0","job":"J141","entry":"J141","left":0.75,"width":0.25,"top":0,"rows":1,"cores":"4 cores"}],
      "progress": [{"job":"J141","percent":50}], "nextUp": []
    }]
  }
}
```

### View and schedule fields

| Object | Fields |
|---|---|
| Root | `paused` and `finish` give the global hold flag and status text. Each `counts[]` entry has category `look`, numeric count `jobs`, label `word` and selection flag `picked`. |
| Filters | `find` is the search string. `spans[]` pairs `minutes` with a `choice`. `projects[]` pairs `hue` with a `choice`. A choice has `name` and `picked`. |
| Lists | `active` holds running rows, `rows` waiting rows and `finished` ended rows. `selected` is an opened row or `null`. `collapsed` describes the list state. `waitingTitle`, `finishedTitle`, `more` and `nothing` are display strings. |
| `timeline` | Grouped history has `title`, `more` and `tracks[]`. Each track has `id`, `name` and `runs[]`. Each card has a unique `key`, display `title`, `time`, `detail`, description `about`, status `look` and color index `hue`. |
| `schedule` | `now` is a position on the axis. `showNow` means the range reaches now, `live` follows the clock and `compressIdle` signals compression. `clock`, `range`, `shortRange` and `detail` are labels. |
| Navigation | `earlier`, `later`, `canZoomIn` and `canZoomOut` indicate available actions. `zoomAt` is the anchor fraction. |
| Axis | `marks[]` has position `at`, label `text` and `gone` for past ticks. `gaps[]` has `left`, `width`, `label` and description `about` for compressed intervals. |
| `schedule.lanes[]` | Computer `id`, `name`, platform `system`, unavailability reason `closed`, severity `closedTone` and nullable settings target `settings`. |
| Lane resources | `resources.cpu` and nullable `resources.gpu` are labels. `cpuFill`, `gpuFill` and lane `ramFill` are fractions. `coreUsage` compares booked cores with the limit. `ram` has `label`, `usage`, `percent`, `pressure`, `tone` and `about`. Each `bars[]` entry has `left`, `width`, `height` and a RAM `reading` with the same fields. |
| Lane meters | `meters[]` gives `kind`, `label`, `value`, used fraction `fill`, `caption`, `pressure` (text and tone) and minimum plot height `minHeight`. Compare the current plot height with this threshold for each meter. The CPU value uses physical cores. CPU and GPU report High at 90% utilization, disk below its free-space reserve. |
| Lane geometry | `rows` counts concurrent job rows, with a minimum of one. `plotHeight`, `defaultHeight` and `minHeight` are pixels. |
| Lane columns | `clips[]` covers actual running time through completion or now. `progress[]` and `nextUp[]` are separate columns for progress and possible placements, with no future time scale. |
| Clip in any column | `key` identifies a bar, `job` the run, `entry` the corresponding row. `menu` holds optional controls. `archive` flags history without a local job. `left` and `width` are fractions, `top` is the zero-based job row and `rows` is one. `cores` labels the allocation. History `about` includes original slot numbers. |
| Clip labels | `percent` is numeric. `look`, `hue` and `priorityHue` select styling. `names` and `more` contain alternative strings. `warned` and `picked` are flags. `about` is a description. |

### Row and control fields

These fields are for displaying the queue. Run changes through the documented CLI commands.
A fresh CLI view normally has no open menus, pending drag or selected detail.

| Row fields | Meaning |
|---|---|
| `id`, `displayId`, `experimentGroup` | Row ID, visible experiment label or J number, and base experiment ID when available. An `archive` row can have no local job. |
| `project`, `name`, `subtitle`, `about` | Project, title, secondary text and description. |
| `hue`, `look`, `status`, `priority`, `priorityHue` | Palette index, state category, status and priority labels, and priority color index. |
| `place`, `ticked`, `movable`, `resume`, `boundary` | Nullable queue position and selection flag, ability to move, resume hint and whether the previous waiting row has a different priority. |
| `file`, `params[]` | Shared input name or empty for a mixed batch. Each parameter has `name`, display `value` and a `varies` flag. |
| `machine`, `system`, `lastSeen`, `cores`, `memory`, `gpuText` | Machine label, nullable platform, flag for stale offline readings, and resource labels. |
| `started`, `ended`, `elapsed`, `timeHint`, `nextUp`, `nextHint` | Formatted times, time description, proposed placement and its explanation. |
| `progress` | Display strings `percent`, `text`, `more`, nullable `remark` with `text` and severity `tone`, and `parts[]` with `look`, run count `runs` and numeric `percent`. |
| `preview`, `detail` | Array of `{name, value}` facts and nullable expanded details. |
| `controls` | Nullable `target` ID, `fields` of choices, nullable `group` index into root `choices`, nullable `keep` checkbox and `buttons`. A checkbox has `checked` and `mixed`. |
| Control field | `hint`, setting `kind`, `label` and `options[]`. Each option has `name`, `picked`, nullable `hue` and a nullable `edit`. |
| Option edit | A priority string or a tagged object with `machine.id`, `cores.count`, `memory.gb`, `gpu.on` or `keep.keep`. A null resource choice means automatic allocation. |
| Button | `label` is display text, `command` is a UI action (`startNext`, `pause`, `resume`, `stop`, `remove`, `again`) and `danger` marks a destructive action. |

At the root, `choices` groups shared control fields and `reuseLists` describes list reuse
by the desktop. `tickAll` is the selection checkbox. `bulk` carries `text` and `controls`.
`stop` carries prompt `title`, `text` and `label`. A drag `preview` describes `id`, target
`anchor`, placement `after`, `title`, `text`, `warning` and flags `ready` and `bad`.
These optional controls can be `null`. For the full display types see the
[queue view](../../backend/pages/src/queue/mod.rs), [slot layout](../../backend/pages/src/queue/schedule.rs)
and [row controls](../../backend/pages/src/shared/job.rs).

## Python environments

`comsolq python --json` returns a top-level object. This example shows one computer.

```json
{
  "pythonVersion": 1,
  "pythonEnvironments": {
    "win": [
      {"name": "science", "version": "3.12.8", "platform": "win-amd64",
       "packages": {"numpy": "2.2.0", "scikit-image": "0.25.0"}}
    ]
  }
}
```

`pythonVersion` identifies this API. Each machine ID maps to its last reported array.
Check machine connectivity separately. Check `error` first on each entry. When present,
it explains a failed probe. Otherwise `version` is the interpreter version, `platform`
is Python's platform tag and `packages` maps normalized distribution names to installed
versions. This command returns no interpreter paths as configuration choices.
See [environment setup](python.md#environment-setup).

An online machine missing from `pythonEnvironments` is still checking its environments.
An empty array means it reported no environments. Offline machines have no current
report. The queue can accept submissions and resource edits during that first check. It can start
a job only when the same computer meets the core and memory requirements and reports
the named environment with every required package. Auto can use any such computer.

## Machine

```text
comsolq machine --json
comsolq machine win --json
comsolq machine check win --json
comsolq machine win --cores 8 --memory 24 --gpu off --keep-free 50 --dry-run --json
comsolq machine mac --pause --dry-run --json
comsolq machine mac --resume --dry-run --json
comsolq machine mac --stop-helper --dry-run --json
comsolq machine mac --reconnect --dry-run --json
comsolq machine add "Lab PC" --ssh lab --dry-run --json
comsolq machine remove "Lab PC" --dry-run --json
```

`machine` returns `now`, the `machines` array and, when available, a `machineCodes` map by computer ID.
`machine NAME` returns the machine object itself with `machineCode` when registered.
Use the ID or an unambiguous name prefix. This example
uses generic hardware and paths. Treat paths, addresses and logs as local information.

```json
{
  "id": "win", "name": "Windows", "address": null, "system": "Windows", "chip": "CPU",
  "cores": 16, "coreLimit": 8, "memory": 32, "memoryMb": 32768, "memoryLimit": 24,
  "ram": {"atMs": 1790000000000, "usedMb": 12288, "totalMb": 32768, "pressure": "normal"},
  "cpuLoad": {"atMs": 1790000000000, "percent": 25},
  "gpu": {"name": "GPU", "memory": 8}, "gpuAllowed": true, "gpuInUse": false,
  "disk": 120, "diskTotal": 512, "diskKeep": 50, "comsol": "D:\\COMSOL",
  "version": "6.4", "folder": "D:\\jobs", "online": true, "paused": false,
  "lastSeen": 1790000000, "use": {"cores": 3, "memory": 5}, "others": {"cores": 1, "memory": 7}
}
```

| Machine field | Meaning |
|---|---|
| `id`, `name`, `address` | Stable machine ID, editable display name and SSH destination. `null` address identifies the queue computer. |
| `system`, `chip`, `cores`, `coreLimit` | Operating system, CPU description, physical cores and allowed cores. |
| `coreGroups` | Detected CPU groups with name, physical core count and logical thread count, when available. |
| `memory`, `memoryMb`, `memoryLimit` | Rounded RAM in GB, capacity in MB and concurrent booking budget in GB. The budget may reach 1.5 times installed RAM, rounded down to whole GB. |
| `memoryHoldPercent`, `memoryFreezePercent`, `memoryStopPercent` | System RAM used, in whole percentages. Defaults are 90, 95 and 97. Hold delays starts. Freeze and Stop require a job currently above its own RAM booking. |
| `probeMemory` | Optional GB reserved by local mesh probes. Include these alongside the bookings of active jobs on this computer. |
| `ram` | Optional current [RAM reading](#recording). |
| `cpuLoad`, `gpuLoad` | Optional whole-device samples with `atMs` (Unix milliseconds) and numeric `percent` (0 to 100). Check freshness and `online` before showing a value as live. |
| `gpu`, `gpuAllowed`, `gpuInUse` | Card with `name` and `memory` in GB or `null`, permission to use it, and whether a runner job uses it. |
| `disk`, `diskTotal`, `diskKeep` | Free space, capacity and minimum free space in GB. |
| `comsol`, `version`, `folder` | COMSOL path (can be empty), COMSOL version and job directory on this computer. |
| `online`, `paused`, `lastSeen` | Connection flag, hold on new starts and last contact time in seconds. |
| `helper` | Optional transition or stop state. `draining` finishes current work, `closing` shuts down, `stopped` stays off, `connecting` reconnects and `failed` signals trouble. |
| `use`, `others` | Runner usage and other program usage. Both contain fractional `cores` and `memory` in GB. |

### Owner operations

| Action | Options and response |
|---|---|
| `machine NAME` with limits | `--cores N` and `--memory GB` also accept `max` on an existing machine. `--gpu on\|off` allows or forbids GPU use. `--keep-free GB` sets the disk reserve. Choose `--pause` or `--resume` to control new starts. Applying only limits returns `{message, undo}`. |
| RAM thresholds | `--memory-hold N`, `--memory-freeze N`, `--memory-stop N`. Set any subset with 1 ≤ Hold < Freeze < Stop ≤ 100. Each action requires usage strictly above its threshold. |
| Change metadata | `--name NAME`, `--ssh ADDRESS`, `--comsol FOLDER`, `--folder FOLDER`. These edits and previews of limits return a report with `data.id`, `data.machine` and `data.dryRun`. Read `machine NAME` again for live samples. |
| `machine add NAME --ssh ADDRESS` | Register a helper. Can include initial limits. An actual first add can install a supplied Mac package. Use a trusted SSH alias. |
| `machine check NAME`, `machine remove NAME` | Check availability and COMSOL, or remove the registration. Removal can be refused while busy. Add, check and remove return machine reports like metadata edits. |
| `machine NAME --stop-helper` | Stop taking new work and finish current jobs and transfers before stopping the helper. |
| `machine NAME --reconnect` | Cancel a pending stop or reconnect an offline helper. This changes the helper itself. For an event subscription use `watch --reconnect`. |

Previewing `machine add` or `machine check` makes no connection. Both give `data.id` and
`data.dryRun`. The add preview also includes `name`, `address` and `limits`. Only specified
limits appear, using `coreLimit`, `memoryLimit`, `gpuAllowed`, `diskKeep` and `paused`.

Use either helper action alone, as the owner on the queue computer. A preview gives
`{message, dryRun}`. Applying gives `{message, undo}`. Follow the transition with `machine NAME`.
See [helper setup](commands.md#machine) for registration and installation requirements.

## Recording

```text
comsolq recording --json
comsolq recording --machine win --on --interval 2 --dry-run --json
comsolq recording --machine win --off --dry-run --json
```

```json
{
  "recording": {"win": {"enabled": true, "interval": 5}}, "now": 1790000000,
  "current": {
    "win": {"atMs": 1790000000000, "usedMb": 12288, "totalMb": 32768, "pressure": "normal"}
  },
  "memoryHistory": {"win": [[1790000000000, 12288, 32768, "normal"]]}
}
```

| Field | Meaning |
|---|---|
| `recording` | Map by machine ID to the `enabled` flag and `interval` in seconds. Valid intervals are 2, 5 and 10. |
| `now` | Queue time in seconds. |
| `current` | Map by machine ID. Each value is `null` or a reading with `atMs` in Unix milliseconds, used RAM `usedMb`, total RAM `totalMb` and `pressure`. |
| `pressure` | Increasing severity from `normal` to `hold`, `freeze`, `stop`. Current RAM and Windows Commit have independent pressure levels. The separate `commit` map reports `atMs`, `freeMb`, `limitMb` and `pressure`, or null without data. |
| `memoryHistory` | Map by machine ID to arrays of `[atMs, usedMb, totalMb, pressure]`. Up to 25 hours. Older groups keep a high-pressure reading, so spacing can vary. |

`--on` and `--off` are mutually exclusive. `--interval` can be changed separately. Unspecified
settings stay unchanged. Turning off recording preserves live readings and memory protection.
Use `--machine NAME` to filter reads or target a change. Writes require a machine.
A preview returns `{machine, recording, dryRun}`. Applying a change returns `{message, undo}`.

## Engine

```text
comsolq engine --json
comsolq engine status --json
comsolq engine log --lines 40 --json
comsolq engine start --dry-run --json
comsolq engine stop --dry-run --json
comsolq engine restart --dry-run --json
comsolq engine install --window comsol-runner.exe --dry-run --json
comsolq engine install --helper --window "COMSOL runner.app" --dry-run --json
comsolq engine uninstall --dry-run --json
```

`engine` defaults to `status`. Engine commands target the calling computer. A helper also
needs a working link to the queue for status. Offline status returns **exit 5 with a status
object**. The local log remains available.

```json
{
  "message": "The engine runs.", "code": 0, "home": "D:\\runner", "running": true,
  "version": "0.1.0", "installed": true,
  "machines": [{"id":"win","name":"Windows","online":true}],
  "lastStop": null, "last": "2026-09-21 10:00:00 Started, version 0.1.0."
}
```

| Status field | Meaning |
|---|---|
| `message`, `code` | Human-readable status and result code, normally 0 or 5. |
| `home`, `installed` | Local runner directory and whether the per-user installation is registered. |
| `running` | A state query reached the queue. A false value on a helper can also signal a link problem. |
| `version` | Version from the latest local start log entry, or `null`. It can refer to an earlier start even while offline. |
| `machines` | Array of machine `id`, display `name` and `online` flag. Empty when unreachable. |
| `lastStop`, `last` | Most recent stop log line and latest log line, each nullable. |

| Action | Effect and output |
|---|---|
| `engine log [--lines N]` | `{home, lines}` with an array of strings. Default 40, range 1 to 1000. |
| `engine start` | Start locally. Re-enable login startup if installed. |
| `engine stop` | Stop the local process and disable its installed login startup. Running solves continue. |
| `engine restart` | Stop and start. Reconnecting subscribers may receive a replacement snapshot. |
| `engine install [--window PATH]` | Install or update for the current user and start at login. `--window` selects the Windows executable or macOS app bundle. |
| `engine install --helper [--window PATH]` | First helper installation on a new Mac. See [installation prerequisites](commands.md#engine). |
| `engine uninstall` | Stop and remove the installation and login startup while keeping queue data and job folders. |

For these lifecycle changes a preview returns `message`, `home`, `installed`, `dryRun: true`
and `window` (resolved path or `null`). An applied change returns `message`, `home`, `running`
and `installed`. Only the default home supports installation or removal. Treat these as
explicit owner actions. A dashboard should check status before deciding a helper is down.

## Help and version

```text
comsolq help --json
comsolq --help --json
comsolq help watch --json
comsolq progress --help --json
comsolq help agent --json
comsolq --version
```

`help` lists installed commands. A topic requests its built-in guide. `help agent` prints the
agent guide. With `--json` each returns an object with one string field `help`. An unavailable
topic returns 2. These calls work without a running engine. `--version` alone prints the CLI
package version as a line of text. Combining it with `--json` is unsupported.

Use the installed command list to check available options. For operational troubleshooting
see [runner problems](problems.md#the-runner-itself). When updating an integration, verify
the [command dispatch](../../backend/cli/src/main.rs), [progress definition](../../backend/shared/src/queue/progress.rs),
[watch fields](../../backend/shared/src/queue/watch.rs) and [end-to-end checks](../../tools/check_jobs.py).
