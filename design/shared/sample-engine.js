/* Sample data for the design: a simulated engine with one queue for several computers.
 *
 *   sampleEngine.subscribe(listener)   listener(state) at once and after every change
 *   sampleEngine.send(command)         resolves to { ok, message, undo }
 *   sampleEngine.preview(command)      the order as it would be after `set` or `move`
 *   sampleEngine.nextUp()              one group of waiting jobs that fits on the computers
 *   sampleEngine.files(id)             resolves to the files in the folder of a job or batch
 *   sampleEngine.olderRuns()           extends the timeline by one page
 * `state` has the fields of `State` in backend/shared. export-example.mjs saves one for the two apps.
 * Times are Unix seconds (milliseconds on the timeline), memory is in GB, file sizes are in MB. Names, parameters, run times and
 * sizes are examples.
 */
(function () {
  "use strict";

  const SPEED = 12; // simulated seconds per second
  const TICK = 250; // ms
  const BUILD = 25; // seconds until COMSOL has built the model and its mesh
  const COLLECT = 8; // seconds to collect and check the files
  const MARGIN = 1.3; // booked memory as a multiple of the highest earlier use
  const LEAST_MEMORY = 1;
  const LEVELS = ["low", "medium", "high", "cutoff"];
  const CATEGORIES = ["original", "results", "model", "logs", "other"];
  const ENDED_SHOWN = 60; // ended runs in the state
  const FEW_WAITING = 10; // then an agent hands in the next batch

  /* Cores that the runner chooses, and the share of a step that more cores do not shorten. */
  const KINDS = {
    sweep: { cores: 8, withGpu: 16, serial: 0.19 },
    eigen: { cores: 4, serial: 0.45 },
    load: { cores: 8, serial: 0.3 },
    images: { cores: 2, serial: 1 },
  };

  const listeners = new Set();
  const undoLog = new Map();
  let sim;
  let silent = false; // plays an engine that does not answer

  function seeded(seed) {
    return function () {
      seed = (seed + 0x6d2b79f5) | 0;
      let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }

  const count = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
  const rank = (priority) => LEVELS.indexOf(priority);
  const isActive = (job) => job.state === "running" || job.state === "stopping";
  const isEnded = (job) => ["done", "failed", "stopped"].includes(job.state);
  const machineOf = (id) => sim.machines.find((m) => m.id === id);
  const waitingJobs = () => sim.jobs.filter((j) => j.state === "waiting").sort(queueOrder);
  const activeOn = (id) => sim.jobs.filter((j) => isActive(j) && j.run.machine === id);
  const size = (mb) => (mb <= 0 ? "0 KB" : mb * 1024 < 999.5 ? `${Math.max(1, Math.round(mb * 1024))} KB` : mb < 9.95 ? `${mb.toFixed(1)} MB` : mb < 999.5 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(1)} GB`);

  function queueOrder(a, b) {
    return rank(b.priority) - rank(a.priority) || a.order - b.order;
  }

  // ------------------------------------------------------------------ current capacity

  function stepSeconds(job, machine, cores, gpu) {
    if (gpu) return job.gpuStep / machine.gpu.speed;
    const { serial } = KINDS[job.kind];
    return (job.work * (serial + (1 - serial) / cores)) / machine.speed;
  }

  /* Where the job could run. What the owner or an agent has fixed
   * is kept, everything else is chosen. */
  function optionsFor(job, explain = false) {
    const { cores, withGpu } = KINDS[job.kind];
    const options = [];
    for (const machine of sim.machines) {
      if (job.set.machine && job.set.machine !== machine.id) continue;
      const memory = job.set.memory || Math.max(LEAST_MEMORY, Math.ceil(job.peak * MARGIN));
      const add = (wanted, gpu) => {
        const used = job.set.cores || Math.min(wanted, machine.coreLimit);
        options.push({
          machine: machine.id, gpu, cores: used, memory,
        });
      };
      if (explain && closedReason(machine)) {
        add(cores, job.set.gpu === "on");
        continue;
      }
      const useGpu = job.gpuStep && machine.gpu && machine.gpuAllowed;
      const checkGpu = explain && (job.gpuStep || job.set.gpu === "on");
      if (job.set.gpu !== "off" && (useGpu || checkGpu)) add(withGpu || cores, true);
      if (job.set.gpu !== "on") add(cores, false);
    }
    return options;
  }

  function closedReason(machine) {
    if (machine.helperStopped || machine.stopping) return "helper";
    if (!machine.online) return "offline";
    if (machine.paused) return "paused";
    if (machine.disk < machine.diskKeep) return "disk";
    const used = activeOn(machine.id).reduce((n, job) => n + jobMemory(job, sim.now), 0);
    if (reading(machine, sim.now, used).pressure !== "normal") return "pressure";
    return "";
  }

  function holdFor(job, option, room) {
    const { machine, gpu } = option;
    const computer = machineOf(machine);
    const reason = closedReason(computer);
    if (reason === "disk") return { machine, gpu, reason, required: computer.diskKeep, available: computer.disk };
    if (reason === "helper") return { machine, gpu, reason, state: computer.stopping ? "draining" : "stopped" };
    if (reason) return { machine, gpu, reason };
    if (gpu && (!job.gpuStep || !computer.gpu)) return { machine, gpu, reason: "gpuUnavailable" };
    if (gpu && !computer.gpuAllowed) return { machine, gpu, reason: "gpuDisabled" };
    for (const key of ["cores", "memory"]) {
      const limit = key === "cores" ? computer.coreLimit : computer.memoryLimit;
      if (option[key] > limit) {
        return { machine, gpu, reason: key === "cores" ? "coreLimit" : "memoryLimit", required: option[key], available: Math.max(0, room[key]), limit };
      }
    }
    if (gpu && room.gpu < 1) {
      const blockingJob = activeOn(machine).find((j) => j.run.gpu)?.id;
      return { machine, gpu, reason: "gpuBusy", required: 1, available: 0, blockingJob };
    }
    const key = option.cores > room.cores ? "cores" : "memory";
    return { machine, gpu, reason: key, required: option[key], available: Math.max(0, room[key]) };
  }

  /* Sort the report, never the dispatch order. Prefer a live capacity reading in the summary. */
  function explainWait(job, rooms) {
    const ranks = { gpuBusy: 0, cores: 1, coreLimit: 1, memory: 2, memoryLimit: 2, pressure: 3, disk: 3, paused: 4, helper: 5, offline: 6, gpuDisabled: 7, gpuUnavailable: 7 };
    job.holds = optionsFor(job, true).map((option) => holdFor(job, option, rooms.get(option.machine)))
      .sort((a, b) => ranks[a.reason] - ranks[b.reason] || a.machine.localeCompare(b.machine) || Number(b.gpu) - Number(a.gpu));
    const [first] = job.holds;
    if (!first) return "No matching computer is available.";
    const name = machineOf(first.machine).name;
    return {
      gpuBusy: `Waiting for the GPU on ${name}.`,
      coreLimit: `The core limit on ${name} is ${first.limit}.`,
      memoryLimit: `The memory limit on ${name} is ${first.limit} GB.`,
      cores: `Waiting for cores on ${name}.`,
      memory: `Waiting for memory on ${name}.`,
      pressure: `RAM use exceeds the Hold threshold on ${name}.`,
      disk: `Too little free disk on ${name}.`,
      paused: `${name} takes no new jobs.`,
      helper: `${name} · ${first.state === "draining" ? "Finishing current jobs before stopping the helper" : "Helper stopped"}`,
      offline: `${name} is offline.`,
      gpuDisabled: `GPU use is turned off on ${name}.`,
      gpuUnavailable: `The GPU is unavailable on ${name} for this job.`,
    }[first.reason];
  }

  function capacity(machine) {
    return {
      cores: Math.min(machine.coreLimit, Math.floor(machine.cores - machine.others.cores)),
      memory: machine.memoryLimit,
      gpu: machine.gpu && machine.gpuAllowed ? 1 : 0,
    };
  }

  function book(room, option, direction = -1) {
    room.cores += direction * option.cores;
    room.memory += direction * option.memory;
    room.gpu += direction * Number(option.gpu);
  }

  const fits = (room, option) => room.cores >= option.cores && room.memory >= option.memory && room.gpu >= Number(option.gpu);

  function openOptions(job) {
    return optionsFor(job).filter((option) => !closedReason(machineOf(option.machine)));
  }

  const firstFit = (options, rooms) => options.find((option) => fits(rooms.get(option.machine), option));

  /* Give each computer its full capacity once, regardless of when current runs finish. */
  function nextUp() {
    if (sim.paused) return [];
    const rooms = new Map(sim.machines.map((machine) => [machine.id, capacity(machine)]));
    const group = [];
    for (const job of waitingJobs()) {
      if (job.paused || job.blocker) continue;
      const option = firstFit(openOptions(job), rooms);
      if (!option) continue;
      book(rooms.get(option.machine), option);
      group.push({ id: job.id, ...option });
    }
    return group;
  }

  /* Try idle resources everywhere first. Only commit to stops if the entire set would suffice. */
  function choose(job, rooms) {
    const options = openOptions(job).filter((option) => fits(capacity(machineOf(option.machine)), option));
    const free = firstFit(options, rooms);
    if (free) return { option: free, victims: [] };
    if (job.priority !== "cutoff") return null;

    for (const option of options) {
      const room = { ...rooms.get(option.machine) };
      const candidates = activeOn(option.machine)
        .filter((j) => j.priority !== "cutoff" && j.state === "running")
        .sort((a, b) => rank(a.priority) - rank(b.priority) || b.submitted - a.submitted);
      const victims = [];
      for (const candidate of candidates) {
        if (room.cores >= option.cores && room.memory >= option.memory && !candidate.run.gpu) continue;
        book(room, candidate.run, 1);
        victims.push(candidate);
        if (!fits(room, option)) continue;
        // A later GPU or memory release can also cover an earlier CPU deficit.
        for (let i = victims.length - 1; i >= 0; i--) {
          book(room, victims[i].run);
          if (fits(room, option)) victims.splice(i, 1);
          else book(room, victims[i].run, 1);
        }
        return { option, victims };
      }
    }
    return null;
  }

  /* Until stops are confirmed, protect both the occupied slots and any additional capacity needed. */
  function dispatch() {
    const rooms = new Map(sim.machines.map((machine) => {
      const room = capacity(machine);
      for (const job of activeOn(machine.id)) book(room, job.run);
      return [machine.id, room];
    }));
    const waiting = waitingJobs();
    for (const job of waiting) {
      if (job.blocker && (isEnded(job.blocker) || job.blocker.paused || job.blocker.priority !== "cutoff")) job.blocker = null;
      if (job.paused || job.priority !== "cutoff") job.handover = null;
      if (job.handover) reserve(job, rooms);
    }
    for (const job of waiting) {
      job.holds = [];
      if (job.paused) job.why = "Paused.";
      else if (sim.paused) job.why = "The queue is paused.";
      else if (job.blocker) job.why = "Restarts after " + job.blocker.id + ".";
      else if (!job.handover) {
        const chosen = choose(job, rooms);
        if (!chosen) {
          job.why = explainWait(job, rooms);
          continue;
        }
        const { option, victims } = chosen;
        if (!victims.length) {
          start(job, option, sim.now);
          book(rooms.get(option.machine), option);
        } else {
          job.handover = chosen;
          for (const victim of victims) {
            Object.assign(victim, { state: "stopping", stopAt: sim.now + 4, keep: false, blocker: job, why: "Making room for " + job.id });
          }
          reserve(job, rooms);
        }
      }
    }
  }

  function reserve(job, rooms) {
    const { option, victims } = job.handover;
    const stopping = victims.filter(isActive);
    if (!stopping.length || !optionsFor(job).some((o) => SETTINGS.every((key) => o[key] === option[key]))) {
      job.handover = null;
      return;
    }
    job.why = "Waiting for " + stopping.map((j) => j.id).join(", ") + " to stop.";
    const extra = { ...option, gpu: Number(option.gpu) };
    for (const victim of stopping) book(extra, victim.run);
    const room = rooms.get(option.machine);
    for (const key of ["cores", "memory", "gpu"]) room[key] -= Math.max(0, extra[key]);
  }

  // ------------------------------------------------------------------ running jobs

  function start(job, option, at) {
    const machine = machineOf(option.machine);
    const drift = (0.95 + sim.random() * 0.12) * (job.slow ? 1.6 : 1);
    const step = stepSeconds(job, machine, option.cores, option.gpu);
    job.state = "running";
    job.interrupted = false;
    job.attempt = (job.attempt || 0) + 1;
    job.why = "";
    job.run = {
      machine: option.machine, machineCode: sim.machineCodes[option.machine], cores: option.cores, memory: option.memory, gpu: option.gpu,
      start: at, usual: step, step: step * drift, end: at + BUILD + job.steps * step * drift + COLLECT,
    };
  }

  const solved = (job, time) => Math.min(1, Math.max(0, (time - job.run.start - BUILD) / (job.steps * job.run.step)));

  function advance(job, time) {
    if (job.state === "stopping") {
      if (time >= job.stopAt) stopped(job, time);
      return;
    }
    if (job.fails && solved(job, time) >= job.fails) failed(job, job.run.start + BUILD + job.fails * job.steps * job.run.step);
    else if (time >= job.run.end) done(job, job.run.end);
  }

  function ended(job, state, at, files) {
    Object.assign(job, { state, endedAt: at, share: job.run ? solved(job, at) : 0 });
    const machine = job.run?.machine ?? "";
    // Cancelling a held retry does not create a second stopped attempt.
    if (!job.interrupted) sim.history.push({
      source: job.blocker && job.run ? "Attempt " + job.attempt : "", id: job.id, name: job.name, project: job.project, machine, machineName: machineOf(machine)?.name ?? "Unassigned",
      experiment: experimentOf(job), priority: job.priority, machineCores: machineOf(machine)?.cores, system: machineOf(machine)?.system,
      cores: job.run?.cores ?? null, startMs: job.run ? Math.round(job.run.start * 1000) : null, endMs: Math.round(at * 1000), state, replay: false, python: job.python && true,
    });
    sim.history.sort((a, b) => b.endMs - a.endMs);
    if (job.run) addFiles(job, files, at);
    if (job.blocker && job.run) {
      Object.assign(job, { state: "waiting", run: null, interrupted: true, endedAt: null, toldAt: null });
      return;
    }
    const all = submission(job);
    if (all.every(isEnded)) all.forEach((j) => { j.toldAt = at + 5; });
  }

  function done(job, at) {
    ended(job, "done", at, job.results.map(([name, mb]) => ["results", name, mb]).concat(job.keepModel ? [["model", modelName(job), job.model]] : []));
  }

  function failed(job, at) {
    job.error = `The solver did not converge at ${job.word.toLowerCase()} ${Math.floor(job.fails * job.steps) + 1} of ${job.steps}.`;
    ended(job, "failed", at, [["model", "partial.mph", (job.model || 40) * 0.5]]);
  }

  function stopped(job, at) {
    ended(job, "stopped", at, job.keep ? [["model", "partial.mph", (job.model || 40) * solved(job, at)]] : []);
  }

  const submission = (job) => (job.batch ? sim.jobs.filter((j) => j.batch === job.batch) : [job]);
  const modelName = (job) => `${job.file.replace(/\.\w+$/, "")}-result_store.mph`;

  // ------------------------------------------------------------------ folders

  /* Every job or batch has one folder. The runs of a batch share the original files. */
  function folderFor(job) {
    const id = job.batch || job.id;
    if (!sim.projects.includes(job.project)) sim.projects.push(job.project);
    let folder = sim.folders.find((f) => f.id === id);
    if (!folder) {
      const batch = sim.batches.find((b) => b.id === id);
      folder = { id, openedAt: sim.now, name: batch ? batch.name : job.name, project: job.project, agent: job.agent, files: [] };
      sim.folders.unshift(folder);
    }
    for (const [name, mb] of [[job.file, 0.02], ...job.inputs]) {
      if (!folder.files.some((f) => f.category === "original" && f.name === name)) put(folder, "original", name, mb, null);
    }
    return folder;
  }

  function put(folder, category, name, mb, run) {
    folder.files.push({ category, name, mb, run, fetched: false, deletedAt: null });
    sim.machines[0].disk -= mb / 1024;
  }

  function addFiles(job, files) {
    const folder = folderFor(job);
    const vary = () => 0.8 + sim.random() * 0.4;
    for (const [category, name, mb] of files) if (mb > 0) put(folder, category, name, mb * vary(), job.id);
    put(folder, "logs", job.python ? "script.log" : "comsol.log", (0.1 + job.steps * 0.006) * vary(), job.id);
    put(folder, "logs", "runner.log", 0.01, job.id);
    put(folder, "logs", "usage.csv", 0.03 * vary(), job.id);
    if (/\.java$/.test(job.file)) put(folder, "other", job.file.replace(".java", ".class"), 0.03, job.id);
    if (job.python) return;
    if (job.state !== "done") put(folder, "other", "recovery.mph", (job.model || 60) * 0.35 * vary(), job.id);
    put(folder, "other", "status.txt", 0.001, job.id);
  }

  const kept = (folder) => folder.files.filter((f) => !f.deletedAt);
  const jobsOf = (folder) => sim.jobs.filter((j) => (j.batch || j.id) === folder.id);
  const isOpen = (folder) => jobsOf(folder).some((j) => !isEnded(j));

  // Synthetic file events in the preview. Source files precede the run, while logs
  // stay open during a solve. Archived folders have no live job object.
  function fileTimes(folder, file) {
    const job = file.run && sim.jobs.find(j => j.id === file.run);
    const end = job?.endedAt ?? folder.endedAt ?? folder.openedAt;
    const start = job?.run?.start ?? end - 1180;
    const submitted = folder.openedAt ?? start - 90;
    if (file.category === "original") return { createdAt: submitted, modifiedAt: submitted };
    const createdAt = file.category === "logs" ? start : Math.max(start, end - 8);
    return { createdAt, modifiedAt: Math.max(createdAt, end) };
  }

  function publicFolder(folder) {
    const jobs = jobsOf(folder);
    const files = kept(folder);
    const unfetchedCount = files.filter((f) => f.category === "results" && !f.fetched).length;
    const sizes = Object.fromEntries(CATEGORIES.map((c) => [c, files.filter((f) => f.category === c).reduce((sum, f) => sum + f.mb, 0)]));
    return {
      id: folder.id, name: folder.name, project: folder.project, agent: folder.agent, path: `${sim.machines[0].folder}\\${folder.id}`,
      runs: folder.runs || jobs.length, open: jobs.some((j) => !isEnded(j)),
      endedAt: folder.endedAt || Math.max(0, ...jobs.map((j) => j.endedAt || 0)),
      sizes, files: files.length, unfetched: unfetchedCount > 0, unfetchedCount,
    };
  }

  const relativeName = (id, file) => file.run && file.run !== id ? `${file.run}/${file.name}` : file.name;

  function filesIn(id) {
    const folder = sim.folders.find((f) => f.id === id);
    return folder ? kept(folder).map((f) => ({
      ...fileTimes(folder, f), category: f.category, name: relativeName(id, f), mb: f.mb, unfetched: f.category === "results" && !f.fetched,
    })) : [];
  }

  /* Some time after the end an agent copies the results into its project. */
  function agentsFetch() {
    for (const folder of sim.folders) {
      const [job] = jobsOf(folder);
      if (!job || !job.toldAt || sim.now < job.toldAt + 90) continue;
      folder.files.forEach((f) => { f.fetched = f.fetched || f.category === "results"; });
    }
  }

  // ------------------------------------------------------------------ time passes

  function setConnection(machine, online) {
    machine.stopping = !online && activeOn(machine.id).length > 0;
    machine.online = online || machine.stopping;
    machine.helperStopped = !machine.online;
    if (machine.online) machine.lastSeen = sim.now;
  }

  function step(seconds) {
    sim.now += seconds;
    for (const machine of sim.machines) if (machine.online) machine.lastSeen = sim.now;
    for (const job of sim.jobs.filter(isActive)) if (machineOf(job.run.machine).online) advance(job, sim.now);
    for (const machine of sim.machines) if (machine.stopping) setConnection(machine, false);
    dispatch();
    agentsFetch();
    if (sim.goesOn && !sim.paused && waitingJobs().length < FEW_WAITING) { handInNext(); dispatch(); }
    recordMemory(sim.now);
  }

  // ------------------------------------------------------------------ state for the panel

  function logOf(job, time) {
    if (!job.run) return [];
    const finished = Math.floor(solved(job, time) * job.steps);
    const lines = [`${job.file.replace(/\.java$/, ".class")} ${job.params.map(([name, value]) => `${name}="${value}"`).join(" ")}`];
    if (job.python) lines.push(`COMSOLQ_PROGRESS ${Math.floor(solved(job, time) * 100)} ${job.word} ${finished}`);
    else {
      if (time - job.run.start < BUILD) return lines.concat("Building the geometry and the mesh");
      lines.push(`${job.unknowns.toLocaleString("en-US")} unknowns`);
    }
    for (let n = Math.max(1, finished - 3); n <= finished; n++) lines.push(`${job.word} ${n} of ${job.steps}: ${(job.run.step * (0.96 + ((n * 37) % 9) / 100)).toFixed(1)} s`);
    if (job.state === "failed") lines.push(`Error: ${job.error}`);
    if (job.state === "done") lines.push(`Finished, ${count(job.results.length, "file")} written and checked`);
    return lines;
  }

  function experimentOf(job) {
    if (!job.experiment) return;
    const { id } = job.experiment;
    const machineCode = job.run?.machineCode || null;
    return { ...job.experiment, machineCode, displayId: machineCode ? id + "-" + machineCode : id };
  }

  function publicJob(job) {
    const { run } = job;
    const time = job.endedAt ?? (run ? machineOf(run.machine).lastSeen : sim.now);
    const at = run || {};
    const share = run ? solved(job, time) : 0;
    const building = run && time - run.start < BUILD;
    return {
      id: job.id, experiment: experimentOf(job), batch: job.batch, name: job.name, project: job.project, agent: job.agent, file: job.file, params: job.params, own: job.own,
      state: job.state, paused: job.paused, priority: job.priority, order: job.order, keepModel: job.model ? job.keepModel : null,
      set: Object.assign({}, job.set), machine: at.machine || null, cores: at.cores || null, memory: at.memory || null, gpu: Boolean(at.gpu), canUseGpu: Boolean(job.gpuStep),
      start: at.start ?? null, end: job.endedAt, canStop: job.state === "running" || (job.state === "stopping" && Boolean(job.blocker)),
      percent: job.state === "done" ? 100 : Math.min(99, Math.floor(share * 100)),
      step: { word: job.word, done: Math.floor(share * job.steps), total: job.steps },
      python: job.python,
      stage: !isActive(job) ? "" : job.state === "stopping" ? "Stopping" : building ? (job.python ? "Starting Python" : "Building the mesh") : share >= 1 ? "Checking the files" : "",
      inUse: isActive(job) ? { memory: jobMemory(job, time), cores: run.cores * (building ? 0.2 : run.gpu ? 0.4 : 0.72) } : null,
      holds: job.state === "waiting" && job.holds?.length ? job.holds : undefined,
      why: job.why, restartAfter: job.blocker?.id, error: job.error || "",
      warning: job.slow && isActive(job) && share > 0.2 ? `Slow: ${run.step.toFixed(0)} s per ${job.word.toLowerCase()}, usually ${run.usual.toFixed(0)} s.` : "",
      log: logOf(job, time), endedAt: job.endedAt, toldAt: job.toldAt,
    };
  }

  function jobMemory(job, time) {
    return job.peak * (time - job.run.start < BUILD ? 0.3 : 0.92 + 0.08 * solved(job, time));
  }

  // Example background programs change their working sets independently of the solver.
  function otherMemory(machine, time) {
    const t = time - sim.begin;
    const burst = Math.max(0, 1 - Math.abs(t + 430) / 155);
    return machine.others.memory + 7 + 4 * Math.sin(t / 86 + machine.cores) + 0.8 * Math.cos(t / 24)
      + burst * (machine.id === "mac" ? 19 : 11);
  }

  function reading(machine, time, solver) {
    const totalMb = machine.memory * 1024;
    const usedMb = Math.min(totalMb, Math.round((solver + otherMemory(machine, time)) * 1024));
    const above = limit => usedMb * 100 > totalMb * limit;
    const pressure = above(machine.memoryStopPercent) ? "stop" : above(machine.memoryFreezePercent) ? "freeze"
      : above(machine.memoryHoldPercent) ? "hold" : "normal";
    return { atMs: Math.round(time * 1000), usedMb, totalMb, pressure };
  }

  function recordMemory(time) {
    for (const machine of sim.machines) {
      const history = sim.memoryHistory[machine.id] ??= [];
      const latest = history.at(-1)?.[0] ?? 0;
      if (history.length > 1300) history.splice(0, history.length - 1200);
      if (!machine.recording.enabled || time > machine.lastSeen || time * 1000 < latest + machine.recording.interval * 1000) continue;
      const active = sim.jobs.filter((j) => j.run?.machine === machine.id && j.run.start <= time && (!j.endedAt || time < j.endedAt));
      const used = active.reduce((sum, j) => sum + jobMemory(j, time), 0);
      const { atMs, usedMb, totalMb, pressure } = reading(machine, time, used);
      history.push([atMs, usedMb, totalMb, pressure]);
    }
  }

  function publicMachine(machine) {
    const active = activeOn(machine.id).map(publicJob);
    const sum = (key) => active.reduce((total, j) => total + j.inUse[key], 0);
    const wave = 1 + 0.15 * Math.sin(sim.now / 90 + machine.cores);
    const load = (percent) => machine.online ? { atMs: Math.round(sim.now * 1000), percent: Math.min(100, Math.round(percent)) } : null;
    const gpuInUse = active.some((j) => j.gpu);
    return Object.assign({}, machine, {
      use: { cores: machine.online ? sum("cores") : 0, memory: machine.online ? sum("memory") : 0 },
      gpuInUse,
      cpuLoad: load(100 * (sum("cores") + machine.others.cores * wave) / machine.cores),
      gpuLoad: machine.gpu ? load((gpuInUse ? 65 : 4) * wave) : null,
      others: { cores: machine.others.cores * wave, memory: otherMemory(machine, sim.now) },
      memoryMb: machine.memory * 1024,
      commit: machine.online && machine.id === "win" ? {
        atMs: Math.round(sim.now * 1000), freeMb: 19 * 1024, limitMb: 77 * 1024, pressure: "normal"
      } : null,
      ram: machine.online ? reading(machine, sim.now, sum("memory")) : null,
    });
  }

  const snapshot = () => JSON.parse(JSON.stringify({
    experimentVersion: 1, projectCodes: sim.projectCodes, machineCodes: sim.machineCodes,
    memoryHistory: sim.memoryHistory,
    now: sim.now, paused: sim.paused, machines: sim.machines.map(publicMachine), projects: sim.projects, batches: sim.batches,
    jobs: sim.jobs.filter((j) => !(j.interrupted && isEnded(j))).map(publicJob), folders: sim.folders.map(publicFolder),
    runCounts: Object.fromEntries(["done", "failed", "stopped"].map((state) => [state, sim.history.filter((r) => r.state === state).length])),
    timeline: { runs: sim.history.slice(0, sim.shown), total: sim.history.length },
  }));

  function publish() {
    if (silent) return;
    const state = snapshot();
    listeners.forEach((listener) => listener(state));
  }

  // ------------------------------------------------------------------ commands

  const find = (ids) => sim.jobs.filter((j) => ids.includes(j.id));
  const who = (jobs) => (jobs.length === 1 ? jobs[0].id : count(jobs.length, "job"));

  function remember(restore) {
    undoLog.set(++sim.undoNumber, restore);
    return sim.undoNumber;
  }

  /* Puts back settings and places of jobs that still wait. */
  function rememberJobs(jobs) {
    const before = jobs.map((job) => ({ job, was: { set: Object.assign({}, job.set), priority: job.priority, order: job.order, paused: job.paused, state: job.state, endedAt: job.endedAt, toldAt: job.toldAt } }));
    return remember(() => {
      const back = before.filter(({ job }) => !job.run);
      const restored = new Set(back.filter(({ job, was }) => isEnded(job) && was.state === "waiting").map(({ job }) => job.id));
      if (restored.size) sim.history = sim.history.filter((run) => run.source || !restored.has(run.id));
      back.forEach(({ job, was }) => Object.assign(job, was));
      return back.length ? "Undone." : "Too late: already started.";
    });
  }

  const SETTINGS = ["machine", "cores", "memory", "gpu"];

  function settingText(key, value) {
    switch (key) {
      case "machine": return value ? `on ${machineOf(value).name}` : "on any computer";
      case "cores": return value ? count(value, "core") : "cores chosen by the runner";
      case "memory": return value ? `${value} GB` : "memory chosen by the runner";
      case "gpu": return { on: "with the GPU", off: "without the GPU" }[value] || "GPU if it helps";
      case "priority": return `priority ${value}`;
      case "keepModel": return `Keep model ${value ? "on" : "off"}`;
    }
  }

  /* Changes that can be tried out before they are made. */
  const changes = {
    set(command) {
      const keys = [...SETTINGS, "priority"].filter((key) => key in command);
      const jobs = find(command.jobs).filter((j) => j.state === "waiting");
      if (!jobs.length) return { ok: false, message: "A running job keeps its settings." };
      jobs.forEach((job) => {
        for (const key of SETTINGS) if (key in command) job.set[key] = command[key];
        if (command.priority) job.priority = command.priority;
      });
      const words = keys.map((key) => settingText(key, command[key]));
      return { ok: true, message: `${who(jobs)}: ${words.join(", ")}.` };
    },
    /* At a boundary, either neighbouring priority is valid. */
    move(command) {
      const moved = find(command.jobs).filter((j) => j.state === "waiting").sort(queueOrder);
      if (!moved.length) return { ok: false, message: "A running job cannot be moved." };
      const rest = waitingJobs().filter((j) => !moved.includes(j));
      let at;
      if (command.first) at = 0;
      else if (command.before || command.after) {
        at = rest.findIndex((j) => j.id === (command.before || command.after));
        if (at < 0) return { ok: false, message: "The target job is no longer waiting." };
        if (command.after) at++;
      } else if (command.priority) at = rest.filter((j) => rank(j.priority) >= rank(command.priority)).length;
      else at = rest.filter((j) => queueOrder(j, moved[0]) < 0).length;
      if (!command.priority && rest[at]?.priority === "cutoff" && moved.some((job) => job.priority !== "cutoff")) {
        return { ok: false, message: "Choose Cutoff explicitly to move ahead of a Cutoff job." };
      }
      const lowest = rest[at] ? rank(rest[at].priority) : 0;
      const highest = rest[at - 1] ? rank(rest[at - 1].priority) : LEVELS.length - 1;
      if (command.priority && (rank(command.priority) < lowest || rank(command.priority) > highest)) {
        return { ok: false, message: "That place belongs to a different priority." };
      }
      for (const job of moved) {
        job.priority = command.priority || LEVELS[Math.min(highest, Math.max(lowest, rank(job.priority)))];
        if ("machine" in command) job.set.machine = command.machine;
      }
      rest.slice(0, at).concat(moved, rest.slice(at)).forEach((job, i) => { job.order = i; });
      const where = command.first ? "to the front" : command.before ? `before ${command.before}` : command.after ? `after ${command.after}` : "";
      return { ok: true, message: `${who(moved)} moved${where ? ` ${where}` : ""}${command.machine ? ` on ${machineOf(command.machine).name}` : ""}.` };
    },
  };

  const actions = {
    guardedSet({ expected, change }) {
      const invalid = { ok: false, message: "Cannot check this edit. Review the jobs and try again." };
      if (!Array.isArray(expected) || !expected.length || !change) return invalid;
      const jobs = expected.map((job) => job?.id);
      const keys = Object.keys(change);
      if (jobs.some((id) => !id) || new Set(jobs).size !== jobs.length || keys.length !== 1 ||
          ![...SETTINGS, "priority", "keepModel"].includes(keys[0])) return invalid;
      const [key] = keys;
      const keepOnly = key === "keepModel";
      for (const seen of expected) {
        const job = sim.jobs.find((j) => j.id === seen.id);
        const refuse = (why) => ({ ok: false, message: `${seen.id} ${why}. No jobs changed. Review the current values and try again.` });
        if (!job) return refuse("is no longer in the queue");
        if (job.state !== seen.state || isEnded(job) || (!keepOnly && job.state !== "waiting")) return refuse("is now " + job.state);
        if ("gpu" in change && !job.gpuStep) return refuse("cannot use the GPU");
        if (keepOnly && !job.model) return refuse("has no model to keep");
        const fixed = SETTINGS.includes(key);
        const value = fixed ? job.set[key] : job[key];
        if (value !== (fixed ? seen.set?.[key] : seen[key])) return refuse(`has a new setting · ${settingText(key, value)}`);
      }
      if (keepOnly) return actions.keepModel({ jobs, keep: change.keepModel });
      return run({ action: "set", jobs, ...change });
    },
    pause({ jobs: ids, paused }) {
      const jobs = find(ids).filter((j) => j.state === "waiting" && j.paused !== paused);
      if (!jobs.length) return { ok: false, message: "Only waiting jobs can be paused." };
      const undo = rememberJobs(jobs);
      jobs.forEach((j) => { j.paused = paused; });
      return { ok: true, message: `${who(jobs)} ${paused ? "paused" : "may start again"}.`, undo };
    },
    stop({ jobs: ids, keep, note }) {
      const waiting = find(ids).filter((j) => j.state === "waiting");
      const running = find(ids).filter((j) => j.state === "running" || (j.state === "stopping" && j.blocker));
      const undo = waiting.length ? rememberJobs(waiting) : null;
      waiting.forEach((j) => { ended(j, "stopped", sim.now); j.why = note ? `Removed: ${note}` : "Removed before it started."; });
      running.forEach((j) => Object.assign(j, { state: "stopping", blocker: null, keep, stopAt: sim.now + (keep ? 30 : 0), why: note ? `Stopped: ${note}` : "Stopped by you." }));
      return { ok: true, message: [running.length ? `Stopping ${who(running)}` : "", waiting.length ? `${who(waiting)} removed` : ""].filter(Boolean).join(", ") + ".", undo };
    },
    again({ jobs: ids }) {
      const old = find(ids).filter(isEnded);
      const made = old.map((job) => add(Object.assign({}, job, {
        id: `J${sim.nextId++}`, batch: null, state: "waiting", run: null, blocker: null, handover: null, interrupted: false, attempt: 0, endedAt: null, toldAt: null, error: "", why: "", fails: null, slow: false,
        name: job.batch ? `${sim.batches.find((b) => b.id === job.batch).name}, ${job.own.map(([, value]) => value).join(", ")}` : job.name, set: Object.assign({}, job.set),
      })));
      return { ok: true, message: `${who(old)} queued again as ${made.map((j) => j.id).join(", ")}.` };
    },
    /* Can be changed until the job has ended. */
    keepModel({ jobs: ids, keep }) {
      const jobs = find(ids).filter((j) => !isEnded(j) && j.model);
      jobs.forEach((j) => { j.keepModel = keep; });
      return { ok: true, message: `${who(jobs)}: the solved model ${keep ? "is kept" : "is not kept"}.` };
    },
    queue({ paused }) {
      sim.paused = paused;
      return { ok: true, message: paused ? "Queue paused. Running jobs go on." : "The queue goes on." };
    },
    registerProject({ name, code }) {
      name = name.trim();
      code = code.trim().toUpperCase();
      if (!name || !/^[A-Z]+$/.test(code)) return { ok: false, message: "Enter a project name and a code using letters A to Z." };
      if (sim.projectCodes[code]?.toLowerCase() === name.toLowerCase()) return { ok: true, message: `${name} already uses ${code}.` };
      if (sim.projectCodes[code] || Object.values(sim.projectCodes).some(other => other.toLowerCase() === name.toLowerCase())) {
        return { ok: false, message: "That project name or code is already registered." };
      }
      sim.projectCodes[code] = name;
      if (!sim.projects.includes(name)) sim.projects.push(name);
      return { ok: true, message: `Registered ${name} as ${code}.` };
    },
    machineCode({ id, code }) {
      code = code.trim().toUpperCase();
      if (!/^[A-Z][A-Z0-9]*$/.test(code)) return { ok: false, message: "Start with a letter and use only letters and digits." };
      if (Object.entries(sim.machineCodes).some(([key, value]) => key !== id && value === code)
        || sim.jobs.some(job => job.run?.machineCode === code && job.run.machine !== id)
        || sim.history.some(run => run.experiment?.machineCode === code && run.machine !== id)) {
        return { ok: false, message: "That code belongs to another computer." };
      }
      sim.machineCodes[id] = code;
      return { ok: true, message: `New runs on ${machineOf(id).name} use ${code}.` };
    },
    record({ machine: id, enabled, interval }) {
      const machine = machineOf(id);
      if (!machine) return { ok: false, message: "Choose a registered computer." };
      if (![2, 5, 10].includes(interval)) return { ok: false, message: "Choose a sample interval of 2, 5 or 10 seconds." };
      const previous = machine.recording;
      machine.recording = { enabled, interval };
      const message = enabled ? `Recording on ${machine.name} every ${interval} seconds.` : `Recording paused on ${machine.name}.`;
      return { ok: true, message, undo: remember(() => { machine.recording = previous; return "Undone."; }) };
    },
    machine(command) {
      const machine = machineOf(command.machine);
      const keys = ["coreLimit", "memoryLimit", "memoryHoldPercent", "memoryFreezePercent", "memoryStopPercent", "gpuAllowed", "diskKeep", "paused", "name", "address", "comsol", "folder", "online"].filter((key) => key in command);
      const { memoryHoldPercent: hold, memoryFreezePercent: freeze, memoryStopPercent: stop } = { ...machine, ...command };
      if (![hold, freeze, stop].every(Number.isInteger) || !(1 <= hold && hold < freeze && freeze < stop && stop <= 100)) {
        return { ok: false, message: "Use whole percentages from 1 to 100 in order: Hold < Freeze < Stop." };
      }
      if (command.memoryLimit !== undefined && (!Number.isInteger(command.memoryLimit) ||
          command.memoryLimit < 1 || command.memoryLimit > Math.floor(machine.memory * 1.5))) {
        return { ok: false, message: "Choose a booking budget up to 1.5 times installed RAM." };
      }
      if (command.diskKeep >= machine.diskTotal) return { ok: false, message: `The disk of ${machine.name} has only ${machine.diskTotal.toLocaleString("en-US")} GB.` };
      const stopRequested = machine.stopping || machine.helperStopped;
      const before = Object.fromEntries(keys.map((key) => [key, machine[key]]));
      Object.assign(machine, Object.fromEntries(keys.map((key) => [key, command[key]])));
      if ("online" in command) setConnection(machine, command.online);
      const say = {
        coreLimit: () => `Jobs may use ${count(machine.coreLimit, "core")} on ${machine.name}.`,
        memoryLimit: () => `Jobs may book ${machine.memoryLimit} GB on ${machine.name}.`,
        memoryHoldPercent: () => "Hold new jobs above " + hold + "% system RAM.",
        memoryFreezePercent: () => "Freeze over-budget jobs above " + freeze + "% system RAM.",
        memoryStopPercent: () => `Stop over-budget jobs above ${machine.memoryStopPercent}% system RAM on ${machine.name}.`,
        gpuAllowed: () => `COMSOL ${machine.gpuAllowed ? "may use" : "leaves"} the GPU of ${machine.name}${machine.gpuAllowed ? "" : " alone"}.`,
        diskKeep: () => `${machine.diskKeep} GB stay free on ${machine.name}.`,
        paused: () => (machine.paused ? `${machine.name} takes no new jobs.` : `${machine.name} takes jobs again.`),
        online: () => machine.stopping ? `${machine.name} will stop after its running jobs finish.` :
          machine.online ? `${machine.name} is connected.` : `${machine.name} is offline.`,
        name: () => `Now called ${machine.name}.`,
        address: () => `${machine.name} is reached at ${machine.address}.`,
        comsol: () => `COMSOL on ${machine.name}: ${machine.comsol}`,
        folder: () => `Jobs on ${machine.name} run in ${machine.folder}`,
      };
      return { ok: true, message: say[keys[0]](), undo: remember(() => {
        Object.assign(machine, before);
        // An interrupted connection is different from a request to stop the helper.
        if ("online" in command) {
          if (stopRequested || before.online) setConnection(machine, !stopRequested);
          else Object.assign(machine, { stopping: false, helperStopped: false });
        }
        return "Undone.";
      }) };
    },
    /* The engine connects, installs its part there and reads what the computer has. */
    connect({ name, address }) {
      if (!/^[\w.@:-]+$/.test(address)) return { ok: false, message: `No answer from ${address}. Try the same address in a terminal: ssh ${address}` };
      const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
      if (machineOf(id)) return { ok: false, message: `There already is a computer called ${name}.` };
      let code = "L";
      for (let i = 2; Object.values(sim.machineCodes).includes(code); i++) code = "L" + i;
      sim.machineCodes[id] = code;
      sim.machines.push({
        id, name, address, system: "Ubuntu 24.04", chip: "Threadripper 7970X", cores: 32, coreGroups: [{ name: "cores", cores: 32, threads: 64 }], coreLimit: 32, memory: 128, memoryLimit: 102, recording: { enabled: true, interval: 5 }, memoryHoldPercent: 90, memoryFreezePercent: 95, memoryStopPercent: 97, speed: 1.05,
        gpu: { name: "RTX A5000", memory: 24, speed: 0.8 }, gpuAllowed: true, disk: 1630, diskTotal: 2000, diskKeep: 10, others: { cores: 0.6, memory: 6 },
        comsol: "/usr/local/comsol64/multiphysics", version: "6.4", folder: "~/comsol-jobs", online: true, paused: false, lastSeen: sim.now,
      });
      return { ok: true, message: `${name} added. It takes jobs from now on.` };
    },
    /* Whether the computer answers at its address. */
    check({ machine: id }) {
      const machine = machineOf(id);
      return { ok: true, message: machine.online ? `${machine.name} answers. COMSOL ${machine.version} is there.` : `No answer from ${machine.address}.` };
    },
    remove({ machine: id }) {
      const machine = machineOf(id);
      if (activeOn(id).length) return { ok: false, message: `${count(activeOn(id).length, "job")} still running on ${machine.name}. Pause it first and wait for the end.` };
      const at = sim.machines.indexOf(machine);
      sim.machines.splice(at, 1);
      waitingJobs().filter((j) => j.set.machine === id).forEach((j) => { j.set.machine = null; });
      return { ok: true, message: `${machine.name} removed.`, undo: remember(() => { sim.machines.splice(at, 0, machine); return "Undone."; }) };
    },
    /* The files go to a trash folder on the same disk, so this takes no time and can be undone. */
    clean({ paths, unfetched, preview }) {
      const wanted = new Set(paths);
      const matches = sim.folders.filter((f) => !isOpen(f)).flatMap((folder) => kept(folder).map((file) => ({
        file, path: `${folder.id}/${file.category}/${relativeName(folder.id, file)}`,
      }))).filter(({ path }) => wanted.has(path));
      const approved = matches.filter(({ file }) => unfetched || file.category !== "results" || file.fetched);
      const token = JSON.stringify(matches);
      if (!preview) return { ok: true, preview: token, paths: approved.map(({ path }) => path),
        kept: matches.length - approved.length, mb: approved.reduce((n, { file }) => n + file.mb, 0) };
      if (preview !== token || !approved.length) return { ok: false, message: "The selection changed. Check it again." };
      const ids = [...new Set(approved.map(({ path }) => path.split("/")[0]))];
      const files = approved.map(({ file }) => file);
      const freed = files.reduce((sum, f) => sum + f.mb, 0);
      files.forEach((f) => { f.deletedAt = sim.now; });
      sim.machines[0].disk += freed / 1024;
      return {
        ok: true, message: `${size(freed)} deleted from ${count(ids.length, "folder")}.`,
        undo: remember(() => {
          files.forEach((f) => { f.deletedAt = null; });
          sim.machines[0].disk -= freed / 1024;
          return `${size(freed)} brought back.`;
        }),
      };
    },
    reveal({ folder, subpath = "" }) {
      const { path } = publicFolder(sim.folders.find((f) => f.id === folder));
      return { ok: true, message: `The app opens ${path}${subpath} here.` };
    },
    undo({ number }) {
      const restore = undoLog.get(number);
      undoLog.delete(number);
      return restore ? { ok: true, message: restore() } : { ok: false, message: "This can no longer be undone." };
    },
    /* Done by the app itself, because no engine answers. */
    engine() {
      silent = false;
      return { ok: true, message: "The engine runs again." };
    },
  };

  function run(command) {
    if (!changes[command.action]) return Object.assign({ undo: null }, actions[command.action](command));
    const undo = rememberJobs(command.action === "move" ? waitingJobs() : find(command.jobs));
    return Object.assign({ undo }, changes[command.action](command));
  }

  /* Try a change, read the new order, and put everything back. */
  function preview(command) {
    const before = waitingJobs().map((job) => ({ job, was: { set: Object.assign({}, job.set), priority: job.priority, order: job.order } }));
    const order = before.map(({ job }) => job.id).join();
    const result = changes[command.action](command);
    const jobs = Object.fromEntries(waitingJobs().map((j, i) => [j.id, { priority: j.priority, place: i + 1 }]));
    const changed = waitingJobs().map((j) => j.id).join() !== order || before.some(({ job, was }) => job.priority !== was.priority || SETTINGS.some((key) => job.set[key] !== was.set[key]));
    before.forEach(({ job, was }) => Object.assign(job, was));
    return JSON.parse(JSON.stringify(Object.assign({ changed, jobs }, result)));
  }

  // ------------------------------------------------------------------ example jobs

  const COVER = {
    name: "Fan cover, dense sweep", project: "fan-noise", agent: "Claude Code", file: "FanCover.java", inputs: [["cover.mphbin", 12]], kind: "sweep", word: "Frequency", steps: 98,
    work: 96, gpuStep: 19, peak: 4.7, unknowns: 632040, params: [["mesh", "coarse"], ["ribs", "on, off"], ["freq", "10 to 490 Hz"]],
    results: [["response.csv", 0.1], ["metrics.json", 0.01], ["field_120Hz.png", 0.9], ["field_120Hz.gif", 6.4]], model: 610, keepModel: true,
  };
  const FULL = Object.assign({}, COVER, {
    name: "Fan cover, full mesh", steps: 6, work: 1500, gpuStep: 0, peak: 34, unknowns: 1304421, params: [["mesh", "full"], ["ribs", "on"], ["freq", "90 to 290 Hz"]],
    results: [["response_full.csv", 0.1], ["metrics.json", 0.01], ["field_200Hz.png", 0.9]], model: 980,
  });
  const BLADES = {
    project: "fan-noise", agent: "Claude Code", file: "BladeModes.java", inputs: [["blade.mphbin", 3]], kind: "eigen", word: "Mode", steps: 5,
    work: 162, peak: 2.2, unknowns: 96310, params: [["modes", "5"]], results: [["modes.csv", 0.1], ["metrics.json", 0.01], ["modes.png", 0.6]], model: 9,
  };
  const CLIP = {
    project: "snap-clip", agent: "Codex", file: "ClipStiffness.java", inputs: [["clip.mphbin", 7]], kind: "load", word: "Load step", steps: 24,
    work: 76, peak: 7.1, unknowns: 310220, params: [["load", "0 to 1.2 N"]], results: [["force_disp.csv", 0.1], ["metrics.json", 0.01], ["clip_stress.png", 0.9]], model: 120,
  };
  const MOUNT = {
    name: "Mount transmissibility", project: "motor-mount", agent: "Codex", file: "MotorMount.java", inputs: [["mount.mphbin", 21]], kind: "sweep", word: "Frequency", steps: 49,
    work: 88, gpuStep: 15, peak: 6.9, unknowns: 485436, params: [["version", "v2"], ["freq", "30 to 300 Hz"]], results: [["transmissibility.csv", 0.1], ["metrics.json", 0.01], ["mount_90Hz.png", 0.9], ["mount_90Hz.gif", 6.4]], model: 380, keepModel: true,
  };
  const MODES = {
    name: "Mount eigenmodes", project: "motor-mount", agent: "Claude Code", file: "MountModes.java", inputs: [["mount.mphbin", 21]], kind: "eigen", word: "Mode", steps: 24,
    work: 74, peak: 8.5, unknowns: 485436, params: [["base", "fixed"], ["modes", "24"]], results: [["modes.csv", 0.1], ["metrics.json", 0.01], ["mode_01.png", 0.9]], model: 190, keepModel: true,
  };
  const IMAGES = {
    name: "Field images, mount v2", project: "motor-mount", agent: "Codex", file: "FieldImages.java", inputs: [["MotorMount.mph", 380]], kind: "images", word: "Image", steps: 6,
    work: 55, peak: 2.3, unknowns: 485436, params: [["views", "6"], ["version", "v2"]], results: Array.from({ length: 6 }, (_, i) => [`view_${i + 1}.png`, 0.9]), model: 0,
  };
  const STACK = {
    project: "layer-stack", agent: "Claude Code", kind: "eigen", word: "Solve", steps: 29,
    work: 17, peak: 2.2, unknowns: 460306, params: [["layers", "4"], ["thick", "20 to 160 um"]], results: [["stack.csv", 0.1], ["metrics.json", 0.01], ["strain.png", 0.9]], model: 210,
  };

  const series = (n, first, by, digits, unit) => Array.from({ length: n }, (_, i) => `${(first + i * by).toFixed(digits)}${unit}`);
  const alone = (name, values) => values.map((value) => ({ own: [[name, value]] }));
  const crossed = (a, as, b, bs) => as.flatMap((x) => bs.map((y) => ({ own: [[a, x], [b, y]] })));
  const layouts = (n, from) => Array.from({ length: n }, (_, i) => {
    const file = `layout_${String(from + i).padStart(2, "0")}.mph`;
    return { file, inputs: [[file, 34]], own: [["file", file]] };
  });

  function add(fields) {
    const job = Object.assign({
      batch: null, own: [], inputs: [], state: "waiting", paused: false, priority: "medium", set: { machine: null, cores: null, memory: null, gpu: null },
      run: null, why: "", error: "", slow: false, fails: null, endedAt: null, toldAt: null, keepModel: false,
    }, fields, { submitted: sim.nextOrder, order: sim.nextOrder++ });
    if (!job.id) job.id = `J${sim.nextId++}`;
    sim.jobs.push(job);
    folderFor(job);
    return job;
  }

  /* One submission with several runs. `runs` says what is different in each of them. */
  function addBatch(name, model, runs, fields) {
    const id = `J${sim.nextId++}`;
    sim.batches.push({ id, name });
    return runs.map((run, i) => add(Object.assign({}, model, fields, run, {
      id: `${id}.${i + 1}`, batch: id, name, params: run.own.filter(([key]) => key !== "file").concat(model.params), set: { machine: null, cores: null, memory: null, gpu: null },
    })));
  }

  const NEXT = [
    () => addBatch("Blade modes, thickness sweep", BLADES, alone("thick", series(16, 0.2, 0.05, 2, " mm"))),
    () => addBatch("Clip stiffness, angle scan", CLIP, alone("angle", series(8, 10, 10, 0, "°"))),
    () => addBatch("Layer stack, 8 layouts", STACK, layouts(8, 11)),
    () => add(Object.assign({}, MOUNT, { name: "Mount transmissibility, v3", params: [["version", "v3"], ["freq", "30 to 300 Hz"]] })),
    () => addBatch("Blade modes, gap and thickness", BLADES, crossed("gap", series(5, 0.4, 0.2, 1, " mm"), "thick", series(4, 0.3, 0.2, 1, " mm"))),
    () => add(Object.assign({}, COVER, { name: "Fan cover, loss factor 0.12", params: [["mesh", "coarse"], ["eta", "0.12"], ["freq", "10 to 490 Hz"]] })),
  ];

  function handInNext() {
    NEXT[sim.nextBatch++ % NEXT.length]();
  }

  /* Folders of the last weeks. Their jobs are no longer in the list. */
  function olderFolders() {
    const random = seeded(8);
    const models = [
      Object.assign({}, COVER, { runs: 1 }), Object.assign({}, BLADES, { name: "Blade modes, gap scan", runs: 18 }), Object.assign({}, MOUNT, { runs: 1 }),
      Object.assign({}, CLIP, { name: "Clip stiffness, load cases", runs: 9 }), Object.assign({}, STACK, { name: "Layer stack, bending", file: "layer_stack.mph", inputs: [["layer_stack.mph", 34]], runs: 6 }),
      Object.assign({}, FULL, { runs: 1 }), Object.assign({}, MODES, { runs: 1 }), Object.assign({}, IMAGES, { runs: 1 }),
    ];
    for (let i = 0; i < 26; i++) {
      const model = models[i % models.length];
      const folder = { id: `J${137 - i * 3}`, name: `${model.name.split(",")[0]}${i < 8 ? "" : `, version ${4 - Math.floor(i / 8)}`}`, project: model.project, agent: model.agent, files: [], runs: model.runs, endedAt: sim.now - (0.3 + i * 1.7 + random()) * 86400 };
      sim.folders.push(folder);
      let run = null;
      const file = (category, name, mb) => folder.files.push({ category, name, mb: mb * (0.7 + random() * 0.6), run, fetched: i > 2 || random() > 0.5, deletedAt: null });
      file("original", model.file, 0.02);
      model.inputs.forEach(([name, mb]) => file("original", name, mb));
      for (let r = 0; r < model.runs; r++) {
        if (model.runs > 1) run = `${folder.id}.${r + 1}`;
        const broke = model.model > 0 && random() < 0.15;
        if (broke) {
          file("model", "partial.mph", model.model * 0.5);
          file("other", "recovery.mph", model.model * 0.35);
        } else {
          model.results.forEach(([name, mb]) => file("results", name, mb));
          if (model.keepModel) file("model", modelName(model), model.model);
        }
        file("logs", "comsol.log", 0.4);
        file("logs", "usage.csv", 0.03);
        file("other", "status.txt", 0.001);
      }
    }
  }

  const at = (job, machine, gpu) => optionsFor(job).find((o) => o.machine === machine && o.gpu === Boolean(gpu));

  /* Runs that began `ago` seconds before now, finished if their time is over. */
  function began(job, machine, ago, gpu) {
    const folder = folderFor(job);
    folder.openedAt = Math.min(folder.openedAt, sim.now - ago - 45);
    start(job, at(job, machine, gpu), sim.now - ago);
    advance(job, sim.now);
    return job;
  }

  function fanExperiment(parameterSet, parameterKey) {
    return { id: "FN8.1." + parameterSet, projectCode: "FN", round: 8, task: 1, taskKey: "cover", parameterSet, parameterKey };
  }

  function afternoon() {
    const bend = add(Object.assign({}, STACK, { name: "Layer stack, bending", file: "layer_stack.mph", inputs: [["layer_stack.mph", 34]], fails: 0.9 }));
    const coarse = add(Object.assign({}, COVER, { name: "Fan cover, coarse sweep", steps: 16, work: 130, gpuStep: 0, params: [["mesh", "rough"], ["ribs", "on, off"], ["freq", "90 to 290 Hz"]], model: 90, keepModel: false }));
    coarse.experiment = fanExperiment(1, "rough");
    const dense = add({ ...COVER, experiment: fanExperiment(2, "coarse") });
    const blades = addBatch("Blade modes, gap sweep", BLADES, alone("gap", series(24, 0.4, 0.05, 2, " mm")));
    const clips = addBatch("Clip stiffness, gap and width", CLIP, crossed("gap", ["0.4 mm", "0.6 mm", "0.8 mm"], "width", ["8 mm", "10 mm", "12 mm", "14 mm"]));
    began(coarse, "win", 2700);
    began(bend, "mac", 2300);
    [1980, 1960, 1940].forEach((ago, i) => began(blades[i], "mac", ago));
    dense.set.cores = 14;
    began(dense, "win", 1130, true);
    for (let i = 3; i < 12; i++) began(blades[i], "mac", sim.now - blades[i - 3].run.end);
    clips[1].slow = true;
    clips[4].fails = 0.4;
    began(clips[0], "win", 1050);
    began(clips[1], "win", sim.now - clips[0].run.end);
    const modes = add(Object.assign({}, MODES, { priority: "high" }));
    modes.set.cores = 8;
    began(modes, "mac", 350);
    began(blades[12], "mac", 300);
    const mount = add(Object.assign({}, MOUNT, { priority: "high" }));
    Object.assign(mount.set, { machine: "mac", cores: 12 });
    const full = add(Object.assign({}, FULL, { priority: "cutoff", paused: true, experiment: fanExperiment(10, "full") }));
    full.set.machine = "win";
    addBatch("Layer stack, 10 layouts", STACK, layouts(10, 1))[0].set.machine = "mac";
    add(Object.assign({}, IMAGES, { priority: "low", paused: true }));
  }

  function pythonScene() {
    const script = {
      name: "Fan response fit", project: "fan-noise", agent: "Codex", file: "fit.py",
      python: { environment: "science", requires: ["numpy"], inputs: ["response.csv"], outputs: ["fit.json"] },
      inputs: [["response.csv", 0.1]], results: [["fit.json", 0.01]], kind: "sweep", word: "Sample", steps: 100, work: 24, peak: 2,
    };
    const sample = (seed) => add({ ...script, params: [["seed_id", String(seed)]], set: { machine: "mac", cores: 2, memory: 4, gpu: null } });
    began(sample(1), "mac", 2400);
    began(sample(2), "mac", 420);
    sample(3).paused = true;
    began(add(COVER), "win", 180, true);
  }

  function forecastScene(offline) {
    const mac = machineOf("mac");
    mac.coreLimit = 15;
    const layer = { ...STACK, file: "layer_stack.mph", inputs: [["layer_stack.mph", 34]] };
    let submittedAt = sim.now - 30 * 60;
    function job(model, name, cores, fields, settings) {
      const sample = add({ ...model, name, ...fields });
      // Space out the submissions already in the queue when the preview opens.
      folderFor(sample).openedAt = submittedAt;
      submittedAt += 125;
      Object.assign(sample.set, { cores }, settings);
      return sample;
    }

    // Both computers were idle between the two sets of runs.
    const cover = { work: 445, peak: 22, experiment: fanExperiment(10, "full") };
    began(job(FULL, "Cover response", 14, cover), "win", 40 * 60);
    began(job(CLIP, "Clip stiffness", 8, { work: 85 }), "mac", 39 * 60);
    began(job(layer, "Layer strain", 7, { work: 51, priority: "low" }), "mac", 38 * 60);
    began(job(BLADES, "Blade modes", 8), "win", 36 * 60);

    began(job(COVER, "Fan acoustics", 14, { steps: 54, priority: "high" }), "win", 15 * 60, true);
    began(job(CLIP, "Clip contact", 8, { fails: 0.36 }), "win", 15 * 60);
    began(job(MOUNT, "Mount response", 9, { work: 108 }), "mac", 14 * 60);
    began(job(layer, "Layer bending", 6, { work: 86 }), "mac", 11 * 60);
    began(job(MODES, "Mount modes", 8, { work: 69 }), "win", 9 * 60);
    if (offline) {
      mac.online = false;
      mac.lastSeen = sim.now - 90;
    }

    job(COVER, "Fan resonance", 14, { priority: "high", steps: 22 }, { machine: "win", gpu: "on", memory: 16 });
    job(CLIP, "Clip preload", 9, { priority: "high", work: 63 }, { machine: "mac" });
    job(BLADES, "Blade flexure", 8, { work: 167 }, { machine: "win", memory: 8 });
    job(layer, "Layer stress", 6, { work: 34 });
    job(MOUNT, "Mount sweep", 12, { priority: "low", work: 42 }, { gpu: "off", memory: 14 });
    job(MODES, "Mount damping", 10, { priority: "low", work: 54 }, { machine: "mac" });
    began(job(FULL, "Cover response", 14, cover), "mac", 55 * 60);
  }

  function load(scene) {
    const now = Date.now() / 1000;
    const showForecast = scene === "forecast" || scene === "offline";
    undoLog.clear();
    silent = false;
    sim = {
      begin: now, memoryHistory: {},
      projectCodes: { FN: "fan-noise" }, machineCodes: { win: "W", mac: "M" },
      now, wall: performance.now(), speed: showForecast ? 1 : SPEED, random: seeded(26), nextId: 139, nextOrder: 1000, undoNumber: 0, nextBatch: 0,
      goesOn: !showForecast && scene !== "empty" && scene !== "python",
      paused: false, projects: ["fan-noise", "snap-clip", "motor-mount", "layer-stack"], jobs: [], batches: [], folders: [], history: [], shown: 2 * ENDED_SHOWN,
      machines: [
        {
          id: "win", name: "Windows", address: null, system: "Windows 11", chip: "Core i9", cores: 24, coreGroups: [{ name: "P-cores", cores: 8, threads: 16 }, { name: "E-cores", cores: 16, threads: 16 }], coreLimit: 24, memory: 64, memoryLimit: 70, recording: { enabled: true, interval: 5 }, memoryHoldPercent: 90, memoryFreezePercent: 95, memoryStopPercent: 97, speed: 1,
          gpu: { name: "RTX 4090", memory: 24, speed: 1 }, gpuAllowed: true, disk: 1249, diskTotal: 1860, diskKeep: 50, others: { cores: 0.9, memory: 9 },
          comsol: "C:\\Program Files\\COMSOL\\COMSOL64\\Multiphysics", version: "6.4", folder: "D:\\comsol-jobs", online: true, paused: false, lastSeen: now,
        },
        {
          id: "mac", name: "Mac", address: "mac", system: "macOS 26", chip: "M5 Pro", cores: 18, coreGroups: [{ name: "Super cores", cores: 6, threads: 6 }, { name: "Performance cores", cores: 12, threads: 12 }], coreLimit: 12, memory: 48, memoryLimit: 36, recording: { enabled: true, interval: 10 }, memoryHoldPercent: 90, memoryFreezePercent: 95, memoryStopPercent: 97, speed: 1.35,
          gpu: null, gpuAllowed: false, disk: 212, diskTotal: 994, diskKeep: 20, others: { cores: 2.4, memory: 11 },
          comsol: "/Applications/COMSOL64/Multiphysics", version: "6.4", folder: "~/comsol-jobs", online: true, paused: false, lastSeen: now,
        },
      ],
    };
    olderFolders();
    if (scene === "python") pythonScene();
    else if (showForecast) forecastScene(scene === "offline");
    else if (scene !== "empty") afternoon();
    if (scene !== "empty") {
      for (let ago = 3600; ago > 0; ago -= ago > 1800 ? 30 : ago > 300 ? 10 : 5) recordMemory(now - ago);
    }
    step(showForecast ? 0 : 1);
    if (scene === "cutoff") {
      // Same Resume action as the first row, then a minute of actual simulated work.
      run({ action: "pause", jobs: ["J146"], paused: false });
      dispatch();
      for (let i = 0; i < 12; i++) step(5);
    }
  }

  load(new URLSearchParams(location.hash.slice(1)).get("scene") || document.documentElement?.dataset?.scene);
  setInterval(() => {
    const wall = performance.now();
    const passed = Math.min(5, (wall - sim.wall) / 1000);
    sim.wall = wall;
    if (silent) return;
    step(passed * sim.speed);
    publish();
  }, TICK);

  window.sampleEngine = {
    nextUp,
    subscribe(listener) {
      listeners.add(listener);
      listener(snapshot());
    },
    async send(command) {
      if (silent && command.action !== "engine") return { ok: false, message: "The engine does not answer." };
      if (command.action === "connect" || command.action === "check") await new Promise((resolve) => setTimeout(resolve, 1200));
      const result = run(command);
      dispatch();
      publish();
      return result;
    },
    preview: async (command) => preview(command),
    files: async (id) => filesIn(id),
    olderRuns() { sim.shown += ENDED_SHOWN; publish(); },

    /* For trying out situations from the console of the browser. */
    load(scene) { load(scene); publish(); },
    silence() { silent = true; },
    offline(id, away) {
      const machine = machineOf(id);
      if (!away) machine.lastSeen = sim.now;
      Object.assign(machine, { online: !away, stopping: false, helperStopped: false });
      dispatch();
      publish();
    },
    pass(seconds) { for (let left = seconds; left > 0; left -= 5) step(Math.min(5, left)); publish(); },
  };
})();
