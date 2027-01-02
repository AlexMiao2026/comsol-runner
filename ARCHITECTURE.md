# Architecture

How the code is divided, who may use whom, and where something new belongs. Why the runner works the way it
does is in the [design](plan/design.md), what comes next in the [roadmap](plan/roadmap.md).

```text
 design/                backend/  Rust, decides everything           frontend/  draws, one for each system
 +-----------------+    +-------------------------------------+      +-----------------------------------+
 | the five pages  |    | engine   the program in the back-   |      | windows   React in a Tauri window |
 | as HTML, with a |    |          ground, with the database  |      | mac       SwiftUI                 |
 | simulated       |    | pages    what the pages show, and   |----->|                                   |
 | engine          |    |          what can be done on them   |      | They draw what `pages` says and   |
 |                 |    | cli      comsolq, for AI agents     |      | pass on what the owner does.      |
 | The model for   |    | shared   what all of them speak     |      |                                   |
 | both windows    |    |                                     |      |                                   |
 +-----------------+    +-------------------------------------+      +-----------------------------------+
```

## One folder for each page

Queen shows the timeline and queue. Jobs has its own list, search and detail view. The window frame
passes job rows and actions between them using the types in `backend/pages/src/shared/job.rs`.

| | Queen | Jobs | Projects | Files | Settings | Shared code | Frame |
|---|---|---|---|---|---|---|---|
| `design/` | `queue/` | `jobs/` | `projects/` | `files/` | `settings/` | `shared/` | `app.html`, `shared/window.js` |
| `backend/pages/src/` | `queue/` | `jobs/` | `projects/` | `files/` | `settings/` | `shared/` | `window.rs`, `link.rs` |
| `frontend/windows/src/` | `queue/` | `jobs/` | `projects/` | `files/` | `settings/` | `shared/` | `Window.tsx` |
| `frontend/mac/` | `Queue/` | `Jobs/` | `Projects/` | `Files/` | `Settings/` | `Shared/` | `App/` |

The design opens from disk. Each page folder has a single HTML layout named after its folder.
[The window](design/app.html) loads the layouts once through local frames and keeps their controllers
and the sample engine alive across page changes. Opening a page directly selects it in the same window.
[The audit](design/index.html) changes the preview size and asks the window to measure its own layout.

```text
design/index.html -> app.html -> queue/queue.html, jobs/jobs.html, projects/projects.html,
                                  files/files.html, settings/settings.html
```

Projects combines job rows and folder totals, and routes navigation through the frame.
The engine and CLI group operations by domain. Queen and Jobs use the same queue and job commands.
The engine's other folders follow a job from submission to collection.

| | Queen and Jobs | Files | Settings | Shared code | Entry point |
|---|---|---|---|---|---|
| `backend/shared/src/` | `queue.rs` | `files.rs` | `settings.rs` | `work.rs`, `connection.rs`, `starting.rs`, `words.rs` | `lib.rs` |
| `backend/engine/src/` | `queue/` | `files/` | `settings/` | `shared/` | `engine.rs` |
| `backend/cli/src/` | `queue/` | `files/` | `settings/` | `shared/` | `main.rs` |

## Rules

1. **A page never uses the folder of another page.** What two of them need goes into `shared` of the same
   block. A page leads to another one through the frame: "Show files" of a job is `Next::Show` in
   `backend/pages`, and `window.rs` changes the page.
2. **One engine owns the queue.** One thread writes its database. Workers handle processes and transfers
   separately and report changes to that thread.
3. **Every sentence is written once.** The engine says what it did and why. `backend/pages` words everything
   else on the pages, for both windows and for the command.
4. **A front end decides nothing.** It knows how a page looks, its fixed labels, and which action belongs to
   which button. It uses `backend/pages`, never the engine.
5. **Types cross over by themselves.** A test compares `frontend/windows/src/shared/contract.ts` with the
   types of the pages and [renews it only when asked](docs/testing.md#what-a-page-edit-needs).
   `frontend/mac/build.sh` writes the Swift types. A field that is missing on one side does not compile.
6. **The HTML design owns the colours and dimensions.** Edit `design/shared/look.css` and run
   `py -3 tools/design_tokens.py` on Windows or `python3 tools/design_tokens.py` on a Mac. It writes
   `frontend/windows/src/shared/tokens.css` and `frontend/mac/Shared/Tokens.swift`. Both windows keep their
   native font choices and controls.

`tools/check.py --rules` checks 1, 4 and 6. On the Mac each page is a module of its own as well, and the compiler
refuses to let it see another one.

## From a click to the picture

```text
                  Request                            Intent
 +-----------+  <------------  +------------------+  <-----------  +------------------+
 |  engine   |                 |  pages::Window   |                |  Windows or Mac  |
 |           |  ------------>  |                  |  ----------->  |                  |
 +-----------+  State / Pulse  +------------------+      View      +------------------+
       ^                                |
       |  Request                       | the same View, printed as text
       +-------------- comsolq <--------+------------ AI agent
```

- **`State`** starts each watch. A `Pulse` carries the clock, machines, changed job positions and the
  new tail of each memory series. Structural changes and skipped messages restart the snapshot. Commands
  waiting for a report subscribe to notices before reading their own report. Upgrade the queue, helper,
  command and windows together when changing either protocol.
- **Resumable job watches** subscribe to notices before querying the queue's ordered SQLite
  log. A notice can wake a reader for many changes. The saved cursor, shared by direct and
  helper connections, determines which changes to deliver next.
- **`View`** holds the current page. On the desktop, Queen shares repeated choices and can reuse the
  previous waiting and finished lists. Files can update its clock, title and free space separately.
  On Windows, the queue table mounts visible rows, nearby rows, keyboard focus and the open preview.
  Live updates replace only changed fields in the WebView. The channel owns its last compact frame.
  Hiding the document or minimizing the native window stops page delivery. Returning to it requests a
  fresh view. The engine keeps working.
- **File search** splits work into pages of folders. The engine filters paths against words left after
  checking the folder name and metadata. A new search replaces the pending pages. Preview and removal
  still use the complete paths selected by the owner.
- **`Intent`** is what the owner did, such as `pause`. The page answers it alone, or makes a `Request` of it.
- **`Memory`** of a page is what the window remembers of it: the filter, the open job.
- **Local clients** use a socket in `~/.comsol-runner` on both systems, with one line of JSON per message.
  The queue engine keeps its database and log there. Tests set `COMSOLQ_HOME` to an empty folder.

## Where something new goes

| New | Steps |
|---|---|
| a value on a page | `engine`: read it from the database. `shared`: a field in the state. `pages`: its words. Both windows: draw it. |
| an action | `shared`: a request. `engine`: `act` and `undo` of the page. `pages`: an intent. A button in both windows, a command in `cli`. |
| a page feature | use one of the five page folders in the design, Rust pages and both windows. Route navigation through the frame. |
| something only the engine does | a folder in `backend/engine/src`, without a page |

It is drawn in `design/` first. The compiler then names every place that does not know a new request or
field yet. An example without an engine is part of both windows (`--example`). It is one moment of the simulated
engine: `node design/export-example.mjs` renews it.

## What works

The command and both windows use the same queue. A Java script, model or [Python script](docs/agents/python.md)
follows this path. The [architecture audit](docs/python-jobs.md) traces the shared code and runtime choices.

```text
 submit --> submission --> schedule --> execution --> runs/worker
                                           |  ^           |
                                           |  +-- events -+
 wait, inbox <-------- queue database <----+
 fetch <-------------- job folders <---- checked outputs
```

1. `submission/` checks inputs, expands a batch and saves originals. `memory/` supplies COMSOL estimates.
   `schedule/` plans starts using limits and available resources.
2. `execution/` records the attempt before launch. `runs/` builds COMSOL or Python commands, controls processes,
   reads logs and checks outputs. On Windows, recovery checks process ID, creation time and membership
   in the named Windows job. The [queue restart test](docs/testing.md#windows-queue-with-local-comsol)
   exercises this path. The older [probe](docs/testing.md#windows-engine-restart) bypasses the queue.
3. `operations/` handles changes and messages. `files/` lists, fetches and cleans files. A wait can
   follow a replacement run. Cleaning a named run targets its own folder.

## Experiment numbers

```text
project code + round + task + parameter set  --> experiment (FN8.2.1)
                                                     |
                                    +----------------+----------------+
                                    v                                 v
                             job J142.1                        job J142.2
                             attempt on W                      attempt on M
                             FN8.2.1-W                         FN8.2.1-M
```

The project supplies [codes and stable keys](docs/agents/commands.md#project).
`backend/shared/src/experiment.rs` defines the fields, label format and selectors.
The queue alone assigns numbers in the [submission transaction](backend/engine/database/README.md).
It takes the suffix from the actual solve attempt. A helper forwards submissions and returns
results using the existing run identity. A label groups comparable runs, so it cannot replace
a J number in a path, control request, recovery record or file transfer. Reports can use the
[structured fields](docs/agents/cli-api.md#experiment-numbers) even when the caller is on a helper.

## Live progress and saved events

```text
one worker per attempt --> latest reading --> window connection
                       --> ordered inbox --> queue writer --> SQLite --> scheduler and history
```

- Each worker follows its own files or helper journal. It publishes progress and resource readings
  before handing the event to the queue. A window connection merges the latest readings into active
  rows for the same job and start time. During a gap in queue traffic it checks every 100 ms while
  there are active jobs. With no active jobs it waits for the next queue message.
- The queue owns the only database writer. It takes turns across attempts and commits up to 16
  ordinary events for one attempt at a time. No inbox lock is held during a write. On failure the
  group returns to the front of that attempt's inbox for retry. Other attempts keep their turns.
- A helper reader can send up to 16 events before waiting for a commit. It waits at process start
  and before collecting results. The sequence and changes commit together. Reconnection starts
  from the last committed sequence. Only the queue publishes the final result and 100 percent.
- Live readings are for display. The scheduler, commands that change jobs and resumable watch
  history use committed state.

## Queue recovery and edits

- After a possible launch, a lost connection or refused stop leaves the attempt unconfirmed.
  The queue keeps its booking, stop request and last committed event number. A detached controller
  retries the same attempt with increasing delays up to a minute. Usage alone cannot confirm a stop.
  On Windows, repair of an empty or partial identity journal requires a matching process in the saved
  Windows job, a verified creation time and a matching journal prefix. A process ID alone is unsafe.
- Before clean or undo moves a file, `files/` saves `file-move.json` beside the database. At startup
  and before another move, it checks the operation against the committed event, folder ownership and
  both file names. It finishes committed moves and reverses uncommitted ones. A conflict keeps the
  record and pauses cleaning while the rest of the queue can run.
- Queen and Jobs send the exact runs and expected values captured when the controls were drawn.
  `operations/` checks identity, eligibility and edited fields in the write transaction. One stale
  row rejects the group. Clock updates alone leave the edit valid. The CLI can request the same guard.
- `schedule/` keeps a stable main wait reason and details for each eligible computer and CPU or GPU
  choice. Offline capacity is unknown. The read-only forecast tries waiting jobs in dispatch order
  at each simulated release. A smaller job can use an early opening without changing live bookings.

## One queue across computers

The queue opens one management SSH connection per registered helper and one independent SSH
connection per remote attempt. Each runs `comsolq bridge` against the same helper. SSH sharing
is disabled. The helper owns its workers and has no queue database.

```text
queue --> management SSH --> helper: registration, capacity, forwarded commands and receipts
      --> attempt A SSH  --> worker A: inputs, controls, events, log tails and results
      --> attempt B SSH  --> worker B: inputs, controls, events, log tails and results
```

- A registration owns a random in-memory identifier. Management reconnects reuse it. A new owner
  invalidates the previous owner's task connections. Each task connection can access only its
  attempt and the transfer token returned for that attempt.
- A failed management sample closes the management link only. Active task links keep working.
  When a task link fails its reader reconnects using the same attempt, identity and journal cursor.
  After the queue commits the result it sends the durable cleanup receipt over management.
- Log data travels with worker reads. Each reader keeps up to 256 KiB per log for the current
  attempt. Windows receive byte offsets to refresh the selected log without broadcasting its text.
  Only the verified output transfer publishes the final files.
- Bridge version 6 keeps JSON control messages and carries file blocks as bounded binary
  attachments. A block holds at most 768 KiB of original bytes. The sender uses fast zlib
  only when it saves at least 5%. Up to four requests are in flight per transfer. Upload
  writes run in wire order, downloads commit in cursor order, and heartbeat processing stays independent.
- A helper can reuse original input files from 256 KiB to 64 MiB by SHA-256 and size.
  This 128 MiB memory cache is scoped to one queue registration and cleared on owner change.
  Each hit goes through the same private staging and verification as an upload. The sender
  keeps the original manifest digest and resumes from the receiver's confirmed cursor.
- Startup timings use the queue's monotonic clock. Live stages and acknowledged upload bytes
  are separate from solver progress. A confirmed remote start adds a timing summary to job history.

- `bridge/` manages helper identity, connections and resource reports. `relay/` carries requests and
  replies in both directions. `gateway/` handles commands whose project files live on the helper.
- `runs/transfer/` checks files against a manifest. `runs/worker/` records numbered events so the
  queue can catch up after a disconnect. The helper keeps outputs until the queue has recorded the
  result and acknowledged it. If the helper cannot save an event, check its storage and restart
  the helper to reopen the saved journal. Keep the run folder intact.

See the [roadmap](plan/roadmap.md) for the limits of local replay and the checks on real computers.
