# Panel, commands, progress and live updates

These findings concern the prototype and plan of 2026-12-22. For current behavior, see
[the app preview](../../design/app.html) and [the page specifications](../../plan/design.md#pages). **What became of it:** the [contradictions](#contradictions) were resolved the same day. The owner then
asked for a desktop app with a dark panel and dragging, controlled mainly by commands. So the panel has drag to
reorder, three priorities instead of four, no phone layout, and gets its state from the engine instead of polling.
**[V]** vendor: the maker's documentation or a specification. **[A]** anecdote: user reports. **[M]**
measured on our logs or read in our files. **[N]** inference. No independent study was opened. *Not confirmed*:
no opened page shows it.

## Short answer

- **Panel:** keep the prototype's schedule, list and detail view. Fix the [contradictions](#contradictions).
- **Agents:** command line only. `wait` needs a time limit and more exit codes. MCP can come later.
- **Time left:** set the range by method. The planned 8 % is far too narrow near the end of a job without steps.
- **Live updates:** the panel asks for the state every 2 seconds with `fetch`. No open stream.

## Panel patterns

| Pattern | Question it answers | Seen in | Verdict |
|---|---|---|---|
| Reason beside each waiting job | Why is it not running? | Slurm: `Resources`, `Priority`, `Dependency` [V] | Keep, as sentences |
| Each machine with its first failed check | Why not on the other machine? | Deadline, "Job Render Candidates" [V] | Add to the detail view |
| Unmet demand of the whole cluster | What is short? | Ray; the page links it to no waiting task [V] | Skip |
| Bar split by the state of the runs | How far is the sweep? | OpenCue, OpenCueWeb [V] | Keep for batches |
| Cores x time schedule | When does it start? What is free? | OAR DrawGantt, not confirmed | Keep on wide screens |
| Different colours for down and locked | Broken, or closed on purpose? | OpenCueWeb hosts [V] | Keep |
| Age of the last refresh, old rows stay | Is this current? | OpenCueWeb [V] | Keep |

## Decisions

- **a. Why a job waits.** One sentence with the missing resource and the job that holds it, as in the prototype.
  Slurm's codes mostly give only the class [V]. The detail view should add a line for the other machine [N].
- **b. Priority.** Four named levels and "Start next". Deadline and OpenCueWeb use numbers up to 100 [V], too fine
  for under 10 active jobs [N]. No drag to reorder: in Deadline, dragging a job sets a dependency [V].
- **c. Bulk stop.** Ask only when running jobs are included, with count and names. Waiting jobs leave at once,
  with Undo. OpenCueWeb asks before every kill, lists names from two jobs on, and describes no undo [V].
- **d. Stop or kill.** One "Stop…" button, both ways in its dialog, the gentle one preselected. Words [N]: "Stop
  and keep the solved steps. Saves `partial.mph`, not the listed files. Usually seconds, longer in a large
  model." / "Kill now. Nothing is kept."
- **e. Offline and unknown.** Prefect calls a worker offline after three missed heartbeats, at most 90 s [V].
  With one every 5 s that is 15 s. Its jobs become "Unknown", with the last value and its age: a sleeping or
  restarted laptop looks the same from Windows [N].
- **f. Phone.** Alerts, state, progress, time left and Stop; the rest in the detail view, as in the prototype.
  OpenCueWeb hides its sidebar and puts all actions behind a "⋮" button [V].

## Progress and time left

How often the true time left was inside the range [M]. Logs of at least 30 s: 142 whose setup ran more than
once, and 142 with at least 4 steps. "Earlier runs" means all other runs of the setup, later ones included.

| Method | Range | 25 % of the run | 50 % | 75 % | 90 % |
|---|---|---:|---:|---:|---:|
| earlier runs only | 8 % of the time left, as designed | 72 % | 62 % | 42 % | 18 % |
| earlier runs only | 8 % of the usual run time | 82 % | 82 % | 82 % | 82 % |
| steps so far, at least 2 | 8 % of the time left | 84 % | 90 % | 69 % (29 logs) | |

1. **Steps known:** elapsed time x steps left / steps done, plus or minus 10 % of the time left and at least one
   step. 10 % held in 9 of 10 logs up to half of the run [M]; the one-step minimum is untested [N].
2. **Earlier runs only:** median minus elapsed time, plus or minus 13 % of the median, which held in 9 of 10
   logs [M]. The error is a difference between whole runs, so it does not shrink towards the end [N].
3. **Past the range:** "Longer than usual (6 to 7 min)". 7 of 63 runs with 3 or more others outlasted them all [M].
4. **New setup without steps:** only the running time, as in the prototype.
5. **Planned start:** "Starts about 14:20". Slurm says "expected" [V]; how wrong it is, is not confirmed.

## Agent interface

| | Claude Code | Codex |
|---|---|---|
| Foreground command | 2 min, at most 10, then it can move to the background [V] | not confirmed |
| Background command | no limit in a local session; unattended 30 min (10 with `-p` and a text prompt), at most 2 h [V] | goes on; an empty poll waits at most 5 min by default [V] |
| When it ends | the session is woken [V, tool text of this session] | an idle session is not, 0 of 2 trials, issue open [A] |
| Cost of waiting | none while it sleeps [N] | empty polls: 30 % of input tokens in a 17-hour sample [A] |
| Watched output | every line is an event; ends after 5 min, at most 30 [V] | not confirmed |
| MCP call | moves to the background after 2 min [V] | stops after 60 s by default [V] |
| MCP tasks | from 2.1.304; desktop and VS Code from 2.1.331 [V] | not in the support table, not confirmed |

In the MCP specification of 2026-07-28 tasks are an optional extension: the server returns a handle, the client
polls it. A broken stream loses its request and the progress messages on it [V].

**Recommendation: command line now.** Both agents and the owner can use it. MCP would add wake-up and progress
only in Claude Code, where `wait` in the background already wakes the session. A server with MCP tasks can follow
once Codex supports them or an agent without a shell needs it. What to change [N]:

1. `wait` returns 0 done, 1 failed, 2 wrong call, 3 stopped, 4 still running, 5 runner not reachable. `--for 9m`
   ends with 4 and the current state, for unattended sessions.
2. Claude Code runs `wait` in the background. Codex submits, continues, and looks with `list` later.
3. `watch` prints stage changes and every 10 %, not every step.
4. Answers stay under 10,000 characters, what Claude Code reads of a failed command [V]: reason, last log lines, log path.
5. A repeated submission says that it returned an existing job. Errors name the next command.

## Live updates

- `EventSource` takes an address and `withCredentials`, no header [V]. The design wants a token on every request,
  so a stream would need a cookie or the token in the address [N].
- Any answer but 200 ends the stream for good, and the specification names no way to notice a silently dead
  connection [V]. That is the case after sleep or behind a broken tunnel [N].
- Tabs share the browser's connection limit per server [V]; the number 6 is not confirmed.

**Recommendation: polling.** `fetch` every 2 s with the token header and a 4 s limit, and at once after a command or
when the tab becomes visible. That leaves 1 s of the 3 s in R6 for the worker's report. `runnerFeed.subscribe`
stays, so a stream can replace it. WebSocket is not needed: commands are ordinary requests [N]. OpenCueWeb reloads
every 5 s [V]. The SSH tunnel needs its own check for dead connections (`ServerAliveInterval`, not confirmed).

## Contradictions

The table records the old prototype. Its file names refer to that revision only.

| Where | It says | Finding |
|---|---|---|
| design, Progress 5; `timeLeft` in `sample-feed.js` | 8 % with earlier runs, wider without | Wrong basis, see the table above [M] |
| design, Commands, `wait` | 1 for failed or stopped | No code for a lost tunnel or "still running"; unattended Claude Code stops long waits [V] |
| design, Commands, `watch` | progress as it happens | Every line is an event for Claude Code, for at most 30 min [V] |
| design, Access | a token with every request | Rules out `EventSource`, not polling [N] |
| Original connection banner | "It keeps running there", "Running jobs continue" | Cannot be known without contact [N] |
| `panel.js`, stop dialog | "Takes about 3 seconds" | Longer in a large factorization (design); later exports do not run ([run history](run-history.md)) [M] |
| `panel.css`, phone layout | a phone can use the panel | The runner listens on `127.0.0.1` only; a phone has no tunnel [M] |
| `panel.js`, empty queue | `submit … --kind --steps --out` | In the design these are lines in the script [M] |
| `panel.js`, `drawBulk` | selection survives a filter | A bulk stop can include jobs that are not visible [M] |

## Not found

- Not confirmed, seen only as search summaries: Buildkite, GitHub Actions, Slurm-web, Open OnDemand, DrawGantt, and
  Flamenco (its site refused, 403). Nomad's topology page is missing (404).
- Not opened: studies of progress bars and ranges, Tsafrir et al., the error of `squeue --start`, Slurm MCP servers,
  guides on command lines for agents, and anything on Safari, hidden tabs or waking from sleep.

## Sources

All read 2026-12-22. "Part": only the first part of a long page. Pages without a version show no date.

- [Slurm squeue](https://slurm.schedmd.com/squeue.html), 26.11. [Deadline, Controlling Jobs](https://docs.thinkboxsoftware.com/products/deadline/10.4/1_User%20Manual/manual/job-controlling.html), 10.4. [Prefect workers](https://www.prefect.io/docs/v3/concepts/workers), v3. [Ray Dashboard](https://docs.ray.io/en/latest/ray-observability/getting-started.html), latest. [OpenCueWeb User Guide](https://docs.opencue.io/docs/user-guides/cueweb-user-guide/), part. [CueGUI Cuetopia guide](https://docs.opencue.io/docs/user-guides/cuetopia-monitoring-guide/). [HTML standard, server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html), living standard.
- MCP: [key changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog.md), 2026-07-28. [Tasks extension, SEP-2663](https://modelcontextprotocol.io/seps/2663-tasks-extension.md), final. [Tasks overview](https://modelcontextprotocol.io/extensions/tasks/overview). [Client support table](https://raw.githubusercontent.com/modelcontextprotocol/modelcontextprotocol/main/docs/extensions/client-matrix.mdx), kept by its community.
- Claude Code: [tools reference](https://code.claude.com/docs/en/tools-reference). [MCP](https://code.claude.com/docs/en/mcp), part. Codex: [configuration reference](https://learn.chatgpt.com/docs/config-file/config-reference), part. Issues [32188](https://github.com/openai/codex/issues/32188) and [13733](https://github.com/openai/codex/issues/13733), both open.
