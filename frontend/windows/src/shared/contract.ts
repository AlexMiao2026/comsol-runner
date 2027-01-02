// What the pages show and what can be done on them, from backend/pages. Do not change this file.
// Renew it with `COMSOLQ_REFRESH_CONTRACT=1 cargo test -p comsol-runner-windows --test contract`.

/**
 * One computer.
 */
export type Card = { id: string, code: string | null, name: string, system: System,
/**
 * What it has, in one line.
 */
about: string, status: Remark, helper: HelperControl | null,
/**
 * How it is reached, and its folders.
 */
connection: Array<MachineSetting>, canRemove: boolean, busy: string, coreBands: Array<CoreBand>, physicalFraction: number, physicalLabel: string, virtualLabel: string, bookedFraction: number, normal: string, bands: Array<ThresholdField>, coreGauge: Gauge, budgetGauge: Gauge, budgetSummary: string, booked: string, remaining: string, resources: ResourceUsage, ram: RamReading, recording: boolean, interval: number, recordingHint: string, pressureHelp: string, gpu: Gpu, disk: Disk, takesJobs: boolean, };
/**
 * Something to choose, and whether it is chosen.
 */
export type Choice = { name: string, picked: boolean, };
export type CleanChoice = { order: Order, name: string, size: string, picked: boolean, enabled: boolean, };
export type CleanPreview = { summary: string, action: string, notes: Array<string>, files: Array<string>,
/**
 * Return this value with Delete. Empty selections have no confirmation.
 */
confirmation: string | null, };
export type Cleaning = { canTickAll: boolean, allTicked: boolean, partlyTicked: boolean, text: string, size: string, paths: string, active: string, kinds: Array<CleanChoice>,
/**
 * Empty when there are no uncollected results to include.
 */
warning: string, unfetched: boolean, canPreview: boolean, busy: string, error: string, preview: CleanPreview | null, };
/**
 * One job in the visible time range or a side column. Left and width are fractions of its own column.
 */
export type Clip = { key: string, job: string, entry: string,
/**
 * Next up can edit this run even when its queue row contains several runs.
 */
menu: QueueControls | null, archive: boolean, hue: number, priorityHue: number, look: Look, left: number, width: number, cores: string, top: number, rows: number, percent: number,
/**
 * Names from long to short. The last is the job number, even for an imported run.
 */
names: Array<string>, more: Array<string>, warned: boolean, picked: boolean, about: string, };
export type CodeSettings = { projects: Array<ProjectCode>, projectHelp: string, machineHelp: string, };
export type Column = {
/**
 * What a click on its head puts on top.
 */
order: Order, name: string, about: string, size: string,
/**
 * Its part of everything, from 0 to 1, and in words.
 */
share: number, shareText: string,
/**
 * The bar has to be this many pixels wide for the words.
 */
shareRoom: number, sorted: boolean,
/**
 * The part of this kind marked for cleaning.
 */
marked: number, };
/**
 * The files of a folder, below the column of their kind.
 */
export type Contents = { path: string, kinds: Array<KindFiles>, message: string, };
export type CoreBand = { label: string, cores: number,
/**
 * Number of visible thread cells per core. Missing topology gets one neutral cell.
 */
rows: number, };
/**
 * How many jobs are in a state. A click shows only those.
 */
export type Count = { look: Look, jobs: number, word: string, picked: boolean, };
export type Detail = {
/**
 * Only of a batch.
 */
runs: Runs | null,
/**
 * Of a job, or of the run that was picked.
 */
facts: Facts | null, controls: QueueControls, };
export type Disk = { text: string,
/**
 * The part of it that is in use, from 0 to 1.
 */
used: number,
/**
 * GB that stay free.
 */
keep: number, };
/**
 * A name and its value.
 */
export type Fact = { name: string, value: string, };
export type Facts = { title: string, params: Array<Param>, run: Array<Fact>, remark: Remark | null, peak: string | null, solver: SolverChart | null,
/**
 * Empty: nothing yet.
 */
log: string, events: Array<string>, };
export type File = { name: string, key: string, path: string, label: string, count: string, depth: number, directory: boolean, expanded: boolean, mixed: boolean, ticked: boolean, hue: number, size: string, };
export type FileLine = { key: string, path: string, ticked: boolean, hue: number, name: string, fileType: string, project: string, job: string, category: string, size: string, created: string, modified: string, };
export type FileList = { order: FileOrder, descending: boolean, lines: Array<FileLine>, position: string, previous: boolean, next: boolean, message: string, };
export type FileOrder = "name" | "type" | "project" | "job" | "category" | "size" | "created" | "modified";
/**
 * What the owner does on this page.
 */
export type FilesIntent = { "layout": { list: boolean, } } | { "by": { order: FileOrder, } } | { "step": { forward: boolean, } } | { "find": { text: string, } } | { "project": { name: string | null, } } | { "sort": { order: Order, } } | { "open": { folder: string, } } | { "reveal": { folder: string, } } | { "tick": { folder: string, picked: boolean, } } | { "tickAll": { picked: boolean, } } | { "kind": { order: Order, picked: boolean, } } | { "unfetched": { include: boolean, } } | "preview" | "cancel" | { "delete": { confirmation: string, } };
export type FilesView = { list: FileList | null, storage: Storage,
/**
 * The size of everything, and in how many folders.
 */
total: string, folders: string, free: string, find: string,
/**
 * The first one means all projects.
 */
projects: Array<Choice>,
/**
 * What the head of the first column says. It puts the newest on top.
 */
head: string, newestFirst: boolean, sort: Order, descending: boolean,
/**
 * One for each kind, then one for all of them.
 */
columns: Array<Column>, rows: Array<FolderRow>,
/**
 * Folders of jobs that have not ended, and what stands above them.
 */
unfinished: Array<FolderRow>, unfinishedHead: string,
/**
 * Why there are no rows, if there are none.
 */
nothing: string, cleaning: Cleaning, };
export type FolderRow = { id: string, ticked: boolean, mixed: boolean, count: string, path: string, hue: number, selectable: boolean, name: string, about: string,
/**
 * In the order of the columns.
 */
sizes: Array<Size>, all: string,
/**
 * Only of the open one.
 */
inside: Contents | null, };
export type Gap = { left: number, width: number, label: string, about: string, };
/**
 * A bar for what a computer has, with the limit for jobs and what is in use now.
 */
export type Gauge = { limit: Limit, name: string,
/**
 * `20 of 24`
 */
text: string, value: number, most: number, entrySuffix: string, usage: string, };
export type Gpu = { text: string,
/**
 * COMSOL can use it.
 */
usable: boolean,
/**
 * COMSOL may use it.
 */
allowed: boolean, };
/**
 * The control for a registered helper in Settings.
 */
export type HelperControl = { label: string, hint: string, connect: boolean, enabled: boolean, };
/**
 * What the owner does.
 */
export type Intent = { "show": { page: PageName, } } | { "preferences": { machine: string | null, } } | { "queue": QueueIntent } | { "jobs": JobsIntent } | { "projects": ProjectsIntent } | { "projectQueue": { name: string, } } | { "projectFiles": { name: string, } } | { "files": FilesIntent } | { "settings": SettingsIntent } | { "undo": { number: string, } } | "startEngine";
export type JobChoice = { id: string, group: string, displayId: string, name: string, about: string, hue: number, status: string, look: Look, machine: string, priorityHue: number, priority: QueueField | null, expected: string, progress: string, cores: string, picked: boolean, };
export type JobFilter = "all" | "running" | "queued" | "finished" | "failed" | "stopped";
export type JobMetric = { title: string, value: string, context: string, priority: number | null, };
export type JobsIntent = { "inspect": { id: string, } } | { "browse": { finished: boolean, } } | { "filter": { filter: JobFilter, } } | { "find": { text: string, } } | "reverse";
export type JobsView = { find: string, filter: JobFilter, reversed: boolean, rows: Array<JobChoice>, selected: Row | null, metrics: Array<JobMetric>, stop: StopPrompt | null, more: string, };
export type KindFiles = { marked: boolean, files: Array<File>, };
export type Lane = { id: string, name: string, system: System, closed: string, closedTone: Tone,
/**
 * Target for opening a registered computer from the queue host.
 */
settings: string | null, resources: ResourceUsage, ram: RamReading, ramFill: number, coreUsage: string, meters: Array<LaneMeter>, bars: Array<RamBar>,
/**
 * Concurrent job rows, independent of the number of cores per job.
 */
rows: number,
/**
 * Plot heights in pixels, excluding the RAM strip and separator.
 */
plotHeight: number, defaultHeight: number, minHeight: number,
/**
 * Actual history, followed by two independent columns without a time scale.
 */
clips: Array<Clip>, progress: Array<Clip>, nextUp: Array<Clip>, };
/**
 * Plot height in pixels, excluding the RAM strip and separator.
 */
export type LaneHeight = {
/**
 * The lane ID, including for computers found only in history.
 */
machine: string, pixels: number, };
export type LaneMeter = { kind: MeterKind, label: string, value: string, fill: number, caption: string, pressure: Remark, minHeight: number, };
export type Limit = "cores" | "memory" | "memoryHold" | "memoryFreeze" | "memoryStop";
/**
 * How a job looks. A job that is stopping looks like a running one.
 */
export type Look = "running" | "waiting" | "paused" | "done" | "failed" | "stopped";
/**
 * The engine does not answer.
 */
export type Lost = { text: string,
/**
 * What the button to start it says. Empty: starting it does not help.
 */
start: string, };
export type MachineField = "name" | "address" | "comsol" | "folder";
export type MachineSetting = { name: string, value: string,
/**
 * Absent for the description of the computer that holds the queue.
 */
field: MachineField | null, };
export type Mark = { at: number,
/**
 * Empty where it would stand too close to the clock or to an end.
 */
text: string, gone: boolean, };
export type MeterKind = "cpu" | "ram" | "disk" | "gpu" | "commit";
export type NewComputer = { connecting: boolean, help: string, };
/**
 * What came of the last change.
 */
export type Note = { text: string, bad: boolean,
/**
 * Pass this number back with Undo. A delayed click must never undo a different change.
 */
undo: string | null, };
/**
 * What stands on top: the newest folder, or the one with the most of a kind or of all.
 */
export type Order = "newest" | "name" | "original" | "results" | "model" | "logs" | "other" | "all";
export type Page = { "queue": QueueView } | { "jobs": JobsView } | { "projects": ProjectsView } | { "files": FilesView } | { "settings": SettingsView };
export type PageName = "queue" | "jobs" | "projects" | "files" | "settings";
export type Param = { name: string, value: string,
/**
 * The runs of the batch have different ones.
 */
varies: boolean, };
export type Part = { look: Look, runs: number, percent: number, };
export type Progress = {
/**
 * One part for a job, one for each run of a batch.
 */
parts: Array<Part>,
/**
 * `63%`, or empty.
 */
percent: string, text: string, more: string, remark: Remark | null, };
export type Project = { hue: number, choice: Choice, };
export type ProjectChoice = { name: string, hue: number, summary: string, issue: string, };
export type ProjectCode = { name: string, code: string, };
export type ProjectCount = { label: string, value: string, look: Look, };
export type ProjectDetail = { name: string, hue: number, about: string, counts: Array<ProjectCount>, mode: ProjectMode, runs: Array<ProjectRun>, more: string, storage: Storage, };
export type ProjectFilter = "all" | "running" | "queued" | "failed" | "idle";
export type ProjectMode = "all" | "active" | "queued" | "finished";
export type ProjectRun = { id: string, group: string, badge: string, name: string, hue: number, machine: string, cpu: string, priority: string, priorityHue: number, status: string, look: Look, elapsed: string, about: string, };
export type ProjectsIntent = { "find": { text: string, } } | { "pick": { name: string, } } | "sort" | { "filter": { filter: ProjectFilter, } } | { "runs": { mode: ProjectMode, } };
export type ProjectsView = { query: string, filter: ProjectFilter, sort: string, choices: Array<ProjectChoice>, selected: ProjectDetail | null, };
export type QueueBulk = { text: string, controls: QueueControls, };
export type QueueButton = { label: string, command: QueueCommand, danger: boolean, };
export type QueueCheck = { checked: boolean, mixed: boolean, };
export type QueueCommand = "startNext" | "pause" | "resume" | "stop" | "remove" | "again";
export type QueueControls = {
/**
 * Job, batch or run number. None for all ticked entries.
 */
target: string | null, expected: string, fields: Array<QueueField>, group: number | null, keep: QueueCheck | null, buttons: Array<QueueButton>, };
export type QueueEdit = { "machine": { id: string | null, } } | { "cores": { count: number | null, } } | { "memory": { gb: number | null, } } | { "gpu": { on: boolean | null, } } | "cutoff" | "high" | "medium" | "low" | { "keep": { keep: boolean, } };
export type QueueField = { hint: string, kind: QueueFieldKind, label: string, options: Array<QueueOption>, };
export type QueueFieldKind = "machine" | "cores" | "priority" | "memory" | "gpu";
/**
 * What the owner does on this page.
 */
export type QueueIntent = { "look": { look: Look, } } | { "project": { name: string, } } | { "find": { text: string, } } | { "timelineLook": { look: Look, } } | { "timelineProject": { name: string, } } | { "timelineFind": { text: string, } } | { "span": { minutes: number, } } | { "pan": { forward: boolean, } } | { "dragTimeline": { start: number | null, offset: number, } } | "live" | { "compressIdle": { enabled: boolean, } } | { "focus": { at: number, } } | { "zoom": { at: number, inward: boolean, } } | { "wheel": { at: number, inward: boolean, } } | { "width": { pixels: number, } } | { "resizeLanes": { heights: Array<LaneHeight>, } } | { "open": { id: string, } } | { "pick": { run: string, } } | "allEnded" | "toggleRunning" | "toggleQueued" | "toggleFinished" | { "showRam": { enabled: boolean, } } | { "showNext": { enabled: boolean, } } | "olderRuns" | "refreshLog" | { "tick": { id: string, ticked: boolean, } } | { "tickAll": { ticked: boolean, } } | { "edit": { expected: string, value: QueueEdit, } } | { "command": { target: string | null, command: QueueCommand, } } | { "confirmStop": { keep: boolean, note: string, } } | "cancelStop" | { "step": { id: string, down: boolean, } } | { "dragRow": { id: string, anchor: string, after: boolean, } } | "drop" | "cancelDrag" | { "pause": { paused: boolean, } } | { "openSettings": { machine: string, } } | { "files": { job: string, } };
export type QueueOption = { name: string, picked: boolean, hue: number | null,
/**
 * None for the placeholder when the jobs have different settings.
 */
edit: QueueEdit | null, };
export type QueuePreview = { id: string, anchor: string, after: boolean, title: string, text: string, warning: string, ready: boolean, bad: boolean, };
export type QueueView = { choices: Array<Array<QueueField>>, reuseLists: boolean, counts: Array<Count>, timelineCounts: Array<Count>, timelineProjects: Array<Project>, timelineFind: string,
/**
 * Whether new starts are paused.
 */
finish: string, paused: boolean, spans: Array<Span>, timeline: RunTimeline, schedule: Schedule, projects: Array<Project>, find: string,
/**
 * A running job opened from the chart.
 */
selected: Row | null, previewRevision: number, runningTitle: string, runningCollapsed: boolean, queuedCollapsed: boolean, active: Array<Row>, collapsed: boolean, waitingTitle: string, rows: Array<Row>, finishedTitle: string, finished: Array<Row>, tickAll: QueueCheck | null, bulk: QueueBulk | null, stop: StopPrompt | null, preview: QueuePreview | null,
/**
 * What the button for more ended jobs says. Empty: there are no more.
 */
more: string,
/**
 * Why the list is empty, if it is.
 */
nothing: string, };
export type RamBar = { left: number, width: number, height: number, reading: RamReading, };
export type RamReading = { label: string, usage: string, percent: string, pressure: string, tone: Tone, about: string, };
/**
 * A sentence, and how serious it is.
 */
export type Remark = { text: string, tone: Tone, };
export type ResourceUsage = { online: boolean, status: Remark | null, diskFree: string, diskTotal: string, diskFill: number, ramFree: string, commitFree: Remark | null, commitTotal: string, commitStatus: string, recordingSummary: string, hardware: string, version: string, breakdown: Array<UsageRow>, cpu: string, cpuFill: number,
/**
 * Absent on computers without a GPU that COMSOL can use.
 */
gpu: string | null, gpuFill: number, };
export type Row = {
/**
 * The number of the job or batch.
 */
id: string,
/**
 * The experiment label, or the original job number for unnumbered work.
 */
displayId: string,
/**
 * Empty for legacy jobs. Shared by all devices and attempts of one experiment.
 */
experimentGroup: string, project: string, runtime: string, name: string, subtitle: string,
/**
 * Tooltip with the job number, files, project and agent.
 */
about: string, hue: number, look: Look,
/**
 * Its place in the queue, while it waits.
 */
place: number | null,
/**
 * None once all runs have ended.
 */
ticked: boolean | null, movable: boolean,
/**
 * A history record with no corresponding local job.
 */
archive: boolean,
/**
 * Tooltip for the Resume shortcut. Empty hides it.
 */
resume: string, controls: QueueControls,
/**
 * Empty when the runs of a batch have different files.
 */
file: string, params: Array<Param>, machine: string,
/**
 * Absent when the target is open or the platform is unknown.
 */
system: System | null,
/**
 * Progress comes from the last report of an offline computer.
 */
lastSeen: boolean, cores: string, memory: string, gpuText: string, started: string, ended: string, elapsed: string, timeHint: string, status: string, nextUp: string, nextHint: string,
/**
 * The previous visible waiting row has a different priority.
 */
boundary: boolean, priority: string, priorityHue: number, progress: Progress,
/**
 * A compact summary under the open row on Queen.
 */
preview: Array<Fact>,
/**
 * Only of the open one.
 */
detail: Detail | null, };
export type RunCard = { key: string, title: string, time: string, detail: string, about: string, look: Look, hue: number, };
export type RunTimeline = { title: string, tracks: Array<RunTrack>, more: string, };
export type RunTrack = { id: string, name: string, runs: Array<RunCard>, };
/**
 * Two parameters make a table with one of them on each side. Otherwise `columns` and `sides` are empty.
 */
export type Runs = { corner: string, columns: Array<string>, sides: Array<string>,
/**
 * Row by row.
 */
tiles: Array<Tile>, };
/**
 * Places on the time axis are parts of its width, from 0 to 1.
 */
export type Schedule = { now: number, showNow: boolean, live: boolean, compressIdle: boolean, clock: string, range: string, shortRange: string, earlier: boolean, later: boolean,
/**
 * Default zoom position for commands without an explicit anchor.
 */
zoomAt: number, canZoomIn: boolean, canZoomOut: boolean, detail: string, marks: Array<Mark>, gaps: Array<Gap>, lanes: Array<Lane>, };
/**
 * What the owner does on this page.
 */
export type SettingsIntent = { "registerProject": { name: string, code: string, } } | { "machineCode": { machine: string, code: string, } } | { "record": { machine: string, enabled: boolean, interval: number, } } | { "drag": { machine: string, limit: Limit, value: number, } } | { "limit": { machine: string, limit: Limit, value: number, } } | { "gpu": { machine: string, allowed: boolean, } } | { "keep": { machine: string, gb: number, } } | { "takes": { machine: string, jobs: boolean, } } | { "helper": { machine: string, connect: boolean, } } | { "edit": { machine: string, field: MachineField, value: string, } } | { "check": { machine: string, } } | { "remove": { machine: string, } } | { "adding": { open: boolean, } } | { "add": { name: string, address: string, } };
export type SettingsView = { cards: Array<Card>,
/**
 * An older queue does not accept code settings.
 */
codes: CodeSettings | null,
/**
 * The card requested from Queen. A normal visit opens the full list at the top.
 */
focus: string | null, visit: number, add: NewComputer | null, intervals: Array<number>, };
export type SideComputer = { id: string, name: string, system: System, connection: string, online: boolean, };
export type Sidebar = { computers: Array<SideComputer>, };
export type Size = { marked: boolean,
/**
 * Empty: there is nothing of this kind.
 */
text: string,
/**
 * Its part of the largest size on the page, from 0 to 1.
 */
part: number, };
export type SolverChart = { cursor: number, samples: string, batches: string,
/**
 * Vertical tick labels, from top to bottom.
 */
times: Array<string>, counts: Array<string>, points: Array<SolverPoint>, };
export type SolverPoint = { x: number,
/**
 * Horizontal tick, empty between labelled batches.
 */
tick: string,
/**
 * Fractions of the chart height measured from the bottom.
 */
time: number, count: number, timeLabel: string, countLabel: string, };
export type Span = { minutes: number, choice: Choice, };
export type StopPrompt = { title: string, text: string, label: string, can_keep: boolean, };
export type Storage = { about: string, total: string, parts: Array<StoragePart>, };
export type StoragePart = { label: string, size: string, fraction: number, hue: number, };
/**
 * Which picture stands for a computer.
 */
export type System = "windows" | "mac" | "linux";
export type Tab = { page: PageName, choice: Choice, };
export type ThresholdField = { limit: Limit, name: string, value: number, };
export type Tile = { run: string,
/**
 * What is different in it. In a table it stands on the sides.
 */
name: string, text: string, look: Look, percent: number, warned: boolean, picked: boolean, };
export type TimelineOptions = { showRam: boolean, showNext: boolean, compressIdle: boolean, spans: Array<Span>, customSpan: string, };
export type Tone = "good" | "plain" | "warn" | "bad";
export type UsageRow = { name: string, jobs: string, others: string, limit: string, };
/**
 * Everything there is to draw.
 */
export type View = {
/**
 * For the bar of the window: how much runs and waits.
 */
title: string, tabs: Array<Tab>, sidebar: Sidebar, timelineOptions: TimelineOptions,
/**
 * Nothing until the engine has answered for the first time.
 */
page: Page | null,
/**
 * The time of what is shown.
 */
clock: string, lost: Lost | null,
/**
 * Everything shown is made up.
 */
example: boolean, note: Note | null, };
