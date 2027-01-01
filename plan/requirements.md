# Requirements

The owner answered the first questions on 2026-12-22. Still open are the licence type (Q1) and three
questions that came up later (Q6 to Q8).
The original requests are quoted below. The requirements also reflect the later approved
[five-page design](../design/app.html). The later approval adds Jobs and Projects to the
three pages in the original requests below. Everything marked **derived** was added from the run
history or the standing rules.

## What the owner asked for

All on 2026-12-22. Numbers 7 to 15 came after the first version of the panel, 16 to 20 after the first
complete plan, 21 to 24 with a picture of the resource figures beside the schedule, 25 to 28 after the
panel had its pages, 29 after the memory tests, 30 to 35 (shortened) after a first design of the app with
an overview page and a desktop around it, 36 (shortened) at the start of the code. They decide where they
differ from earlier ones.

| # | Owner's words | In English |
|---|---|---|
| 1 | 我有两台电脑，一台mac，一台Windows，他们之间可以ssh，可以互相trigger comsol跑 | Two computers, a Mac and a Windows machine. They reach each other over SSH and can start COMSOL on each other. |
| 2 | 我想设计一个comsol running controller, 主要用途是帮助AI agent在跑comsol的时候schedule任务，可以实现任务管理，系统资源的自动分配（在两台电脑上！） | A controller that helps AI agents schedule COMSOL runs: task management, and automatic use of the resources of both computers. |
| 3 | 把我的comsol跑动做的更管线化，更流程化，不同的任务，但是让其流程高度一致高度统一，ai agent做脚本、提交到comsol runner，comsol runner自动分配任务，处理任务队列，给ai agent运行状态反馈，并且ai agent可以提交任务、prompt任务（给任务设置优先级、核心数），中止、批量中止任务 | Different tasks, one uniform process. The agent writes a script and submits it. The runner places it, works through the queue and reports back. Agents can submit, set priority and core count, stop one task, and stop many. |
| 4 | 输出也是，输出数据文件、或者comsol直接导出文件 | Outputs are uniform too: data files, or files COMSOL exports directly. |
| 5 | 流式管理，实时显示任务运行状态和百分比 | Live view of every task's state and percentage. |
| 6 | 现在这里明确用户需求，建立计划文件，设置roadmap，实现UI 设计，并且做调研 | In this folder: requirements, plan, roadmap, a working UI design, and research. |
| 7 | 界面暗色背景 | A dark background. |
| 8 | 为app设计合理的数据库 | A sound database for the app. |
| 9 | 可以手动拖拽任务、edit任务以修改优先级、核心数（你目前的track这个模式做的不错） | Drag jobs by hand and edit them to change priority and core count. Keep the tracks, they are good. |
| 10 | 对两个系统的主要系统资源进行监控，并且实时调度 | Monitor the main resources of both systems and schedule in real time. |
| 11 | Windows要考虑GPU资源 | On Windows, take the GPU into account. |
| 12 | 所有的任何操作，都原生支持command line操作（因为以后主要是Agent做控制） | Every single action works from the command line as well, because agents will do most of the control. |
| 13 | 为app设计一套对应的readme，教ai agent如何控制这个app（或者engine） | A set of readme files that teach an AI agent to control the app or the engine. |
| 14 | 要对每个任务的进度、异常进行监控 | Watch progress and anomalies of every job. |
| 15 | app是rust + tauri based，而且实现原生的后台engin和GUI分离（把重逻辑全放到后台rust engin) | Built with Rust and Tauri. The background engine is native and separate from the window, and all heavy logic is in it. |
| 16 | 获取最大计算机资源的信息，然后用户可调 | The app finds out how much each computer has at most. The user can then adjust how much is used. |
| 17 | 具体的执行工程细节他完全不过问，也就是里面计算什么他不需要过问 | It does not care about the engineering inside a run, that is, about what is computed. |
| 18 | 他负责编排的是：异步跑几十个甚至上百倍comsol文件，以及跑具体的comsol文件的时候，传入的参数。谁先跑，谁后跑，按照多少核心跑等等 | It orchestrates: dozens or even hundreds of COMSOL files run in the background, each with its parameters. Which runs first, which later, with how many cores, and so on. |
| 19 | 合理管理comsol的输出文件：原始项目路径，建模文件->传入runner 文件夹-> runner 跑->输出 到runner文件夹（可选保存 跑完的comsol文件，以及各种输出的数据文件、图）->AI从这里再拷贝回去 | It manages the files: the model goes from its project folder into the runner's folder, runs there, and the output goes into the runner's folder (the finished COMSOL file if wanted, data files, pictures). The AI copies it back from there. |
| 20 | 然后runner 还带文件管理 可以按类别清理各项项目的文件 | The runner also manages files: it can clean the files of each project by category. |
| 21 | 合并queue ended activity到一个unified的Queue | Merge "Queue", "Ended" and "Activity" into one unified queue. |
| 22 | 文件管理放到另一个页面 | File management goes to another page. |
| 23 | 最大系统资源等等设置相关的放到另一个界面 | The maximum system resources and everything else about settings go to another screen. |
| 24 | schedualed这里别赘述有什么资源，这里只管理任务 | The schedule does not go on about resources. It only manages jobs. |
| 25 | 要有良好的可视化，让用户知道app在做什么 | Good visualisation, so that the user knows what the app is doing. |
| 26 | 要和AI agents有良好的通讯渠道，必要的时候甚至可以主动通知ai agent信息。并且可以在批任务结束的时候才通知AI（比如说AI一批拿过来10个要算的文件，不是每算一个都通知一遍AI，而是算完完整10个，假设可以算完） | A good channel to the AI agents. When necessary the app tells an agent something by itself. For a batch it does so only at the end: an agent that brings 10 files is told once, after all 10, provided they can all be computed. |
| 27 | 内存evaluate机制，请问这个如何处理呢，我的想法是，避免爆内存。然后我们能不能建立一个ground truth，建立几个case，每个任务的系统内存开销大概是多少，这样可以让AI合理预设资源需求值 | A way to evaluate memory, so that it never runs out. Could we build a ground truth: several cases that say how much memory each kind of task takes, so that an AI can preset sensible needs? |
| 28 | 但是问题在于，如果不实际运行comsol文件划分网格，又很难实际知道有多少网格（是不是至少知道了网格多少才能知道需要多少内存？） | The problem is that without running the COMSOL file and building the mesh nobody knows how many elements there are. Does one not have to know at least the mesh to know the memory? |
| 29 | 请给我可交互的app设计稿 | An interactive design of the app. |
| 30 | 我现在只需要3个页面 … 这3个页面就足够了，弄个总览页面干什么呢？这3个页面是给人看的 | Three pages are enough: queue, files, settings. No overview page. These pages are for people. |
| 31 | 我们可以看到任务的整体的运行状态，再加每一个任务它的排列状态。然后这里边要把任务它的参数什么之类的在底下都显示出来。上面的总览就是类似于一个可视化的任务排布的分布，方便我看到这种异步的跑的运行 | The queue page shows how everything runs and where each job stands. On top a picture of how the jobs are laid out, so that one sees what runs at the same time. Below it each job with its parameters. |
| 32 | 一个任务对应于一个文件夹，然后这个文件夹里边有分类，有原始文件，… 一些运行结果的，然后一些 log 的，然后还有一些其他的杂七杂八的 … 我们清理的时候也是按照这个类别去做清理的，… 有 checkbox，我可以选好几个任务把他们的某一类文件去清理掉 | One job is one folder, sorted into original files, results, logs and other things. Cleaning goes by these kinds: tick several jobs and delete one kind of file of all of them at once. |
| 33 | 设置页面就是设置每个计算机或者说每一个系统它最大的可能资源，… 目前只有2台电脑 Mac 和 Windows，… 还可以有第3台电脑，… 一个是本机，一个是另外一台电脑的 SSH | The settings hold how much of each computer may be used at most. There are two now, a third one is possible. One is this computer, another one is reached by SSH. |
| 34 | 另外还有一个特别重要的部分是让 AI agent 去控制这个软件的一些的底层原理，其他的除此之外的别做太复杂的东西，没有用 | Especially important is how AI agents control the software underneath. Nothing else that is complicated. |
| 35 | 这3个页面的可视化你好好做一做 | Do the visualisation of these three pages really well. |
| 36 | 开始 建立代码文件架构：这个程序是rust heavy的，几乎所有控制、逻辑都挂在rust上，然后Windows上用tauri做界面 … mac上用原生swift，代码架构是后端一块、前端几块（几个平台就几块）、设计的html一块。一个页面、或者说一个功能一个文件夹，尽量减少互相依赖，实在要互相依赖、或者被多个页面复用的，做成shared | Start with the structure of the code. Nearly all control and logic is in Rust. The window is made with Tauri on Windows and in native Swift on the Mac. One block for the backend, one for the front end of each platform, one for the design in HTML. One page, or one function, is one folder, with as few dependencies between them as possible. What several of them really need goes into `shared`. |

## Who uses it

| User | Does |
|---|---|
| AI agents (Claude Code, Codex) on every computer, by command | submit, wait, read results, change priority and cores, stop |
| The owner, on the five pages or by command | watch, change the order, stop, clean up files, set limits, add a computer |

## Requirements

| ID | From | Requirement | Done when |
|---|---|---|---|
| R1 | 1, 2, 33 | One queue for all computers, usable from each of them. | A job submitted on Windows or the Mac can run on either, and both print the same job list. |
| R2 | 2 | Any computer considers all eligible connected computers. A fixed job competes only on its target. Cores, memory and GPU can also be fixed. | In a mixed queue of 12 jobs, bookings stay within limits, one job at a time holds each GPU and every job records why it ran there. A blocked job keeps its place while later jobs that fit start. |
| R3 | 3 | One pipeline for every kind of task: checked and compiled when submitted, then start, run, collect, check. | An eigenvalue job, a frequency sweep and an image export use the same commands and leave the same folder layout. |
| R4 | 3 | Agents submit, set priority and cores, stop one, stop many. Try Cutoff, High, Medium and Low in that order, then submission order within each unless reordered. | Each action has a command with JSON output. A bulk stop ends exactly the selected jobs and leaves no COMSOL process behind. [Cutoff](design.md#cutoff) uses free capacity first, then interrupts only necessary lower-priority runs on one computer. Each stopped attempt remains visible when the job retries from scratch. |
| R5 | 4 | Each job lists its output files in advance: data files or COMSOL exports. | Listed files arrive in the job's output folder. If one is missing or empty the job is reported as failed, even when COMSOL returns exit code 0. |
| R6 | 5 | Live state and percentage. | A change reaches the panel and the agent within 3 seconds. Within an attempt the percentage never goes down, and for sweeps stays within 10 points of the real elapsed share. |
| R7 | 5, 6, 7, 29, 30, 35, 36 | A desktop app with a dark background and five pages including Queen, Jobs, Projects, Files and Settings. On Windows made with Tauri, on the Mac in native Swift. | It opens in a window of its own and stays usable in a narrow one. Text has at least 11 px and a contrast of 4.5:1. Both show the same and can do the same. |
| R8 | 8 | A database keeps queue, history and measurements. | A power cut loses nothing that was reported as saved. With 12,000 jobs no question of the panel takes longer than 50 ms. |
| R9 | 9 | Drag waiting rows to reorder them. Edit priority, cores, memory, computer and GPU in place. | The effect is shown before the job is dropped, applies within 3 seconds and can be undone until the job starts. All of it also works with the keyboard. |
| R10 | 10, 11 | Measure CPU, memory and disk on every computer and the GPU on Windows, COMSOL apart from other programs. | Within a minute of another program taking 8 cores, starts respect the reduced capacity. When it ends, those cores can be used again. |
| R11 | 12, 34 | Everything on the five pages has a command. | For each row of the [table](../docs/agents/commands.md#the-pages-as-commands), page and command have the same effect. |
| R12 | 13, 34 | A guide teaches an AI agent to use the runner. | An agent that has read only the [guide](../docs/agents/README.md) submits a sweep, waits, deals with a failure and fetches the results without help. |
| R13 | 14 | Each running job is watched: step, percentage, time left, and whether it is stuck, hard to converge, slower than usual, above its memory, working on the disk, or not using its GPU. | Each warning comes on a prepared bad run and stays away in 20 good ones. A missing or empty file makes the job failed. |
| R14 | 15, 36 | One native engine in Rust holds all logic. The windows and the commands only use it. | A window can be closed or removed without any effect on queue and jobs. No rule exists twice. |
| R15 | 16, 33 | The engine reads what each computer has: cores, memory, GPU, disk. The owner sets how much of it COMSOL may use. | Page and command show the numbers of the system. A new limit counts for the next job that starts. The GPU can be switched off. |
| R16 | 17, 18 | The runner takes any COMSOL file, a script or a model file (`.mph`), with parameters, and never needs to know what it computes. Hundreds may wait at once. | Files of two unrelated projects run without a change to the runner. With 300 waiting runs a change still reaches the panel within 3 seconds. |
| R17 | 19 | Files go from the project into the runner's folder, results stay there until they are copied back. The solved model is kept only on request. | A run writes nothing into the project folder. `fetch` brings back exactly what the job delivered. |
| R18 | 20, 32 | Every job has one folder, sorted into original files, results, solved models, logs and other files. Several jobs can be ticked and chosen kinds of their files deleted at once. | Exactly the files that were shown before are deleted, and for 10 minutes they can be brought back. Unfinished jobs, the history and the project folders are untouched. |
| R19 | 21, 22, 23, 24, 31 | Show waiting jobs including paused runs above ended jobs. Open running jobs from the chart. | Waiting rows show priority and target. Ended rows show recorded priority and actual computer where known. A job stopped before start stays in history. |
| R20 | 25, 31, 35 | Show only started runs on one time axis, with numbered core slots for each computer. | A live bar extends to now and ends at its recorded finish. Its slots stay fixed when another run starts or ends. Zoom and pan keep all computers aligned. |
| R21 | 26 | The runner tells an agent by itself, once, when everything it handed in together has ended or cannot go on without a decision. | A batch of 10 makes exactly one message, after its last run, also when some fail. An idle session goes on by itself. For a closed one the message waits. A restart of the engine loses none. |
| R22 | 27, 28 | Use the solver's early memory request when visible. Estimates from standard cases guide the first memory bookings. Watch actual use and protect the computer even if the request is missing, unsupported or too low. COMSOL never uses up the memory of a computer. | 20 new models that do not fit together go through the queue, and no other program is disturbed. One whose estimate is far too high runs all the same. One that is too large for every computer fails with the solver's request if seen, otherwise the observed limit and evidence. Every booking says where its number comes from. |
| R23 | 33 | Computers are managed in the settings: this one, and any number of others by their SSH address. | A computer is added with a name and an address, and takes jobs without anything being installed there by hand. Removing it leaves its past jobs in the history. |
| R24 | 36 | The code has one block for the backend, one for the front end of each platform and one for the design. In every block each page has a folder of its own, and what several need is in `shared`. | [`tools/check.py`](../tools/check.py) finds no page that uses another one, and no front end that uses the engine. |

## Derived requirements

| ID | Requirement | Reason |
|---|---|---|
| N1 | Jobs survive a dropped SSH connection. The queue survives a restart of every computer. | On Windows a process started over SSH ends with its session. `ssh mac` failed once during the tests of 2026-12-22. |
| N2 | Success is judged by a completion marker and the listed files. | COMSOL returned exit code 0 for success, stop and cancel. |
| N3 | Nothing is overwritten. Every job has its own folder, and its number is never used again. | Standing rule: never clobber a baseline. |
| N4 | Each machine has a switch that stops new jobs. A job gets no more cores than help it. | The owner's caps keep the machines usable: 8 cores per job on Windows, 16 with the GPU, 12 on the Mac. |
| N5 | The real load counts before a job starts, not only the bookings. | 67 of 122 recorded test runs were disturbed by other programs, all on the earlier Mac. |
| N6 | The same submission sent twice creates one job. | Agents retry. Standing rule: do not launch a duplicate process. |
| N7 | Old scripts and sealed evidence stay as they are. New work uses the runner. | Standing rule on immutable evidence. |
| N8 | A solved `.mph` is kept only on request, and is then named `-result_store`. | The owner's rule: `.mph` files are compact unless they have that name, and the owner decides which ones do. |
| N9 | Only the owner's user account can reach the engine. No network port is open. | A script runs with all rights of the user. |

## Not included

- An overview page, a guide in the app, an icon beside the clock and notices of the system. The queue shows
  what is going on, and the agents are told by the runner.
- Charts of the use over time. The settings show what is in use now, and every run has its `usage.csv`.
- Judging the physics. The runner checks that files are there and hold numbers or a picture.
- Changing the cores of a running job. COMSOL fixes them at start, so the job is stopped and queued again.
- Splitting one solve across computers. A sweep can be submitted as a batch.
- Jobs that start when another one is done. An agent waits and submits the next.
- COMSOL windows opened by hand, `mphserver` sessions, and the owner's separate speed tests.
- Other users and accounts.

## Decisions

| ID | Question | The owner's answer of 2026-12-22 |
|---|---|---|
| Q1 | On how many computers may COMSOL run at the same time? | **To be checked** before enabling remote solves ([more](design.md#licence)). |
| Q2 | Agents must ask before using the other machine today. May the runner use both without asking? | Yes, limited by the switch on each machine. |
| Q3 | How much may COMSOL take in total? | The app reads the maximum of each computer, and the owner adjusts it (R15). |
| Q4 | Does "prompt 任务" mean setting priority and cores? | Yes. |
| Q5 | May a job's input files be copied to the other machine without Git? | Yes, into the run folder only. Repositories are still synced by Git. |
| Q6 | May the settings of Claude Code get a [hook](../research/notes/agent-messages.md#claude-code) that waits for the runner's message, in case an agent forgets to? | **Not decided.** Needed at step 8 of M1. Without it agents are told if they follow the guide. |
| Q7 | Should Windows get a larger page file, for example 48 GB on D:? Then the RAM is the limit again, and a job on the GPU leaves more room for others ([why](../research/notes/memory.md#ram-and-reserved-memory)). It needs administrator rights and a restart. | **Not decided.** Nothing waits for it: the runner works with what is there. |
| Q8 | May Codex get a [rule](../research/notes/agent-messages.md#from-inside-a-sandbox) that lets `comsolq` run outside its sandbox? According to its documentation the sandbox on this PC uses another Windows user, whom the engine would refuse. | **Not decided.** Needed at step 3 of M1, where it is tried out first. If the documentation is right, only Claude Code can use the runner here without the rule. |
