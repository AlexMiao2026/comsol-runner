# Research

Done on 2026-12-22 for the [design](../plan/design.md). Every note marks what was tested here, what
is only documented, and what is not verified.

| Question | Short answer | Note |
|---|---|---|
| What do our own runs show? | COMSOL's percentage is useless for sweeps, counting steps is right within 2 points. Memory of an earlier run times 1.3 is enough. Eigenvalue jobs want 4 cores, not 8. | [run-history.md](notes/run-history.md) |
| How much memory does a new model need, and how is it kept from running out? | Its solver knows it, and asks Windows for all of it at once, a minute or two after the start. That was seen in 16 of 20 models of 3 GB or more. Before that the number of unknowns gives an estimate. Windows can cap a run, and a frozen one goes on later with the same result. | [memory.md](notes/memory.md) |
| How can the runner tell an agent something? | Claude Code goes on when its background command ends. Codex has a command that puts a message into a session. Both are documented, neither was tried. | [agent-messages.md](notes/agent-messages.md) |
| Can an existing queue tool do it? | None was confirmed to cover both machines, bookings of cores, memory and GPU, and a panel. The COMSOL parts would be ours anyway. If building is ever given up: HTCondor. | [schedulers.md](notes/schedulers.md) |
| What does COMSOL offer, and what does the licence allow? | Batch mode is the building block; its cluster features need a floating licence. **Whether two computers may solve at once depends on the type of the licence.** | [comsol-features-and-licence.md](notes/comsol-features-and-licence.md) |
| How should panel, commands and waiting work? | One sentence why a job waits, a time range instead of one number, commands first, and a `wait` with a time limit and clear exit codes. | [interfaces.md](notes/interfaces.md) |
| Is the guide enough for an agent? | An agent that had read only [`docs/agents/`](../docs/agents/README.md) wrote a script that ran at the first attempt, and named the right commands in 8 of 8 situations. After the part about messages and memory was added, another one managed 12 of 12. Of its 15 remarks three were gaps in the design: a run that hangs while others wait for it, files of different kinds in one batch, and examples that `submit` would refuse. All are worked in. After the rule for memory changed, a third one answered 9 of 10 questions about it. The tenth answer was missing in the guide. It is there now, and the contradictions it found are gone. After the commands were grouped like the three pages, a fourth one named usable commands in 15 of 15 situations. Its ten remarks, such as which number to wait for after `again`, are worked in. | tested 2026-12-22 |
| Can Rust and Tauri carry it? | Yes. A local socket instead of a network port, COMSOL runs that outlive the engine, and a light window. Three points must be tried first. | [rust-and-tauri.md](notes/rust-and-tauri.md) |

## What the research changed

| First idea | Now | Because |
|---|---|---|
| show COMSOL's percentage | count finished steps | it was off by 38 points in the median sweep and fell back in 74 of 218 logs |
| time left within 8 % | 10 % with steps, 13 % with earlier runs only | 8 % held for only 18 % of the runs near their end |
| compile when a job starts | compile and check at submission | a mistake is reported in seconds, not after hours in the queue |
| Python worker with a web page on a local port | Rust engine with a local socket that only the user can open | asked for by the owner; also closes the way in from web pages |
| `comsolq` starts the engine when needed | only the system starts it | a program started over SSH ends with the connection, and COMSOL with it |
| the script removes its model, or saves it itself | COMSOL always saves it, the runner deletes it unless it is wanted | it takes a second, and the choice can wait until the job ends |
| wait for other programs before a start | plan with what they leave free | asked for by the owner: real load decides, all the time |
| 16 GB for every new model | an estimate from its size, for the order of the queue | enough for 75 instead of 70 of 80 models, and a third less is booked |
| refuse a model whose estimate is too high | let it start alone, and read what its solver asks for | the estimate would have refused 2 recorded models that ran well, the standard cases alone 7 |
| a run that needs more than booked is only reported | it is capped, frozen if necessary, and tried once more | asked for by the owner: memory must never run out. Four runs together reserved 12 GB in 1.3 s, so watching alone is too slow |
| compare RAM with what is free | also what Windows can still reserve | on this PC that ran out first, above all with the GPU |
| a failure or warning ends `wait`, the agent asks again | one message for everything handed in together | asked for by the owner |
| every agent reaches the engine from its terminal | Codex on Windows probably needs one rule for it | according to its documentation its sandbox runs commands as another Windows user. Not tried |
| the Mac opens the connection to Windows | the computer with the queue opens it to every other one | asked for by the owner: other computers are an SSH address in the settings |

## Decided differently from the notes

The owner's requests came after three of the notes were written. The [interface note](notes/interfaces.md)
advises against dragging and for four priorities, a phone layout and polling. The design has dragging
and three priorities, is a desktop window with [five pages](../plan/design.md#pages), and gets its state from the engine. The
[note on Rust and Tauri](notes/rust-and-tauri.md) also looked at an icon beside the clock and notices. The
owner wants neither.

## Measuring again

The first two scripts only read. They search all COMSOL logs in the folder around this repository and take
a few seconds. The logs behind the numbers here belong to the owner's research projects and are not
published, so other folders give other numbers. The other two scripts run COMSOL on Windows.

| Script | Tests |
|---|---|
| `py -3 research/measure_history.py` | rules for percentage, time left and memory, time for saving models |
| `py -3 research/measure_alarms.py` | rules for warnings |
| `py -3 research/memory_cases.py` | memory of 32 standard cases. It keeps 5 GB free for other programs and writes [`memory-cases.csv`](../backend/engine/src/memory/memory-cases.csv). |
| `py -3 research/memory_request.py` | whether and when a solver asks for its memory, and whether the number is enough. All 18 models take 10 minutes, one about a minute. |

Repeat them when a rule changes, and after the first weeks of real use (M4 in the
[roadmap](../plan/roadmap.md)).
