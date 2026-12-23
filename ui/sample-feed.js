/* Sample data for the design: a simulated engine with one queue for several computers.
 *
 * It offers the calls of the live feed (plan/design.md, "Panel feed"):
 *   runnerFeed.subscribe(listener)   listener(state) at once and after every change
 *   runnerFeed.send(command)         resolves to { ok, message, undo }
 *   runnerFeed.preview(command)      the plan as it would be after `set` or `move`
 *   runnerFeed.files(id)             resolves to the files in the folder of a job or batch
 * Times are Unix seconds, memory is in GB, file sizes are in MB. Names, parameters, run times and
 * sizes are examples.
 */
(function () {
  "use strict";

  const SPEED = 12; // simulated seconds per second
  const TICK = 250; // ms
  const BUILD = 25; // seconds until COMSOL has built the model and its mesh
  const COLLECT = 8; // seconds to collect and check the files
  const MARGIN = 1.3; // booked memory as a multiple of the highest earlier use
  const LEAST_MEMORY = 3;
  const LEVELS = ["low", "normal", "high"];
  const CATEGORIES = ["original", "results", "model", "logs", "other"];
  const ENDED_SHOWN = 60; // ended runs in the state
  const FEW_WAITING = 10; // then an agent hands in the next batch
  const UNDO_FOR = 600; // seconds a deleted file can be brought back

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
  const size = (mb) => (mb < 1 ? `${Math.max(1, Math.round(mb * 1000))} KB` : mb < 1000 ? `${Math.round(mb)} MB` : `${(mb / 1000).toFixed(1)} GB`);

  function queueOrder(a, b) {
    return rank(b.priority) - rank(a.priority) || a.order - b.order;
  }

  // ------------------------------------------------------------------ planning

  function stepSeconds(job, machine, cores, gpu) {
    if (gpu) return job.gpuStep / machine.gpu.speed;
    const { serial } = KINDS[job.kind];
    return (job.work * (serial + (1 - serial) / cores)) / machine.speed;
  }

  /* Where the job could run and how long it would take there. What the owner or an agent has fixed
   * is kept, everything else is chosen. */
  function optionsFor(job) {
    const { cores, withGpu } = KINDS[job.kind];
    const options = [];
    for (const machine of sim.machines) {
      if (job.set.machine && job.set.machine !== machine.id) continue;
      const memory = job.set.memory || Math.max(LEAST_MEMORY, Math.ceil(job.peak * MARGIN));
      const add = (wanted, gpu) => {
        const used = job.set.cores || Math.min(wanted, machine.coreLimit);
        options.push({
          machine: machine.id, gpu, cores: used, memory,
          seconds: BUILD + job.steps * stepSeconds(job, machine, used, gpu) + COLLECT,
        });
      };
      if (job.gpuStep && machine.gpu && machine.gpuAllowed && job.set.gpu !== "off") add(withGpu, true);
      if (job.set.gpu !== "on") add(cores, false);
    }
    return options;
  }

  const roomOf = (machine) => ({ cores: machine.coreLimit, memory: machine.memoryLimit });
  const tooBig = (option, room) => option.cores > room.cores || option.memory > room.memory;

  function usedAt(bookings, time) {
    const used = { cores: 0, memory: 0, gpu: false };
    for (const b of bookings) {
      if (b.start > time || time >= b.end) continue;
      used.cores += b.cores;
      used.memory += b.memory;
      used.gpu = used.gpu || b.gpu;
    }
    return used;
  }

  function fits(bookings, room, option, start) {
    const end = start + option.seconds;
    const moments = [start].concat(bookings.map((b) => b.start).filter((t) => t > start && t < end));
    return moments.every((t) => {
      const used = usedAt(bookings, t);
      return used.cores + option.cores <= room.cores && used.memory + option.memory <= room.memory && !(option.gpu && used.gpu);
    });
  }

  function earliestStart(now, bookings, room, option) {
    if (tooBig(option, room)) return undefined;
    const candidates = [now].concat(bookings.map((b) => b.end).filter((t) => t > now)).sort((a, b) => a - b);
    return candidates.find((t) => fits(bookings, room, option, t));
  }

  /* Why a computer gets no new jobs, or an empty text. */
  const closed = (machine) => (!machine.online ? "has no connection" : machine.paused ? "is paused" : machine.disk < machine.diskKeep ? "has too little free disk" : "");

  /* One pass over the queue in its order. Each job gets the computer where it would finish first and
   * books that time, so a later job can fill a gap but never delays an earlier one. */
  function planQueue(now) {
    const bookings = Object.fromEntries(sim.machines.map((m) => [m.id, activeOn(m.id).map(({ id, run }) => ({
      id, start: run.start, end: Math.max(run.end, now + 1), cores: run.cores, memory: run.memory, gpu: run.gpu,
    }))]));
    const waiting = waitingJobs();
    for (const job of waiting) {
      job.plan = null;
      if (job.paused) {
        job.why = "Paused.";
        continue;
      }
      const options = optionsFor(job);
      let best = null;
      for (const option of options) {
        const machine = machineOf(option.machine);
        if (closed(machine)) continue;
        const start = earliestStart(now, bookings[machine.id], roomOf(machine), option);
        if (start === undefined) continue;
        const end = start + option.seconds;
        if (!best || end < best.end - 1) best = Object.assign({ id: job.id, start, end }, option);
      }
      job.why = reasonFor(best, options, bookings, now);
      job.plan = best;
      if (best) bookings[best.machine].push(best);
    }
    return waiting;
  }

  function reasonFor(plan, options, bookings, now) {
    if (sim.paused) return "The queue is paused.";
    if (!plan) {
      const shut = options.map((o) => machineOf(o.machine)).find(closed);
      if (shut) return `${shut.name} ${closed(shut)}.`;
      const big = options[0];
      const { name, coreLimit, memoryLimit } = machineOf(big.machine);
      return `Needs ${count(big.cores, "core")} and ${big.memory} GB. COMSOL may use ${coreLimit} and ${memoryLimit} GB on ${name}.`;
    }
    if (plan.start <= now) return "Starts now.";
    const { name, coreLimit } = machineOf(plan.machine);
    const used = usedAt(bookings[plan.machine], plan.start - 0.5);
    const freed = bookings[plan.machine].find((b) => Math.abs(b.end - plan.start) < 0.01);
    const until = freed ? ` until ${freed.id} ends` : "";
    if (plan.gpu && used.gpu) return `Waits for the GPU${until}.`;
    if (used.cores + plan.cores > coreLimit) return `Waits for ${count(plan.cores, "core")} on ${name}${until}.`;
    return `Waits for ${plan.memory} GB of memory on ${name}${until}.`;
  }

  // ------------------------------------------------------------------ running jobs

  function start(job, option, at) {
    const machine = machineOf(option.machine);
    const drift = (0.95 + sim.random() * 0.12) * (job.slow ? 1.6 : 1);
    const step = stepSeconds(job, machine, option.cores, option.gpu);
    job.state = "running";
    job.plan = null;
    job.why = "";
    job.run = {
      machine: option.machine, cores: option.cores, memory: option.memory, gpu: option.gpu,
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
    if (job.run) addFiles(job, files, at);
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
      folder = { id, name: batch ? batch.name : job.name, project: job.project, agent: job.agent, files: [] };
      sim.folders.unshift(folder);
    }
    for (const [name, mb] of [[job.file, 0.02], ...job.inputs]) {
      if (!folder.files.some((f) => f.category === "original" && f.name === name)) put(folder, "original", name, mb, null);
    }
    return folder;
  }

  function put(folder, category, name, mb, run) {
    folder.files.push({ category, name, mb, run, fetched: false, deletedAt: null });
    sim.machines[0].disk -= mb / 1000;
  }

  function addFiles(job, files) {
    const folder = folderFor(job);
    const vary = () => 0.8 + sim.random() * 0.4;
    for (const [category, name, mb] of files) if (mb > 0) put(folder, category, name, mb * vary(), job.id);
    put(folder, "logs", "comsol.log", (0.1 + job.steps * 0.006) * vary(), job.id);
    put(folder, "logs", "runner.log", 0.01, job.id);
    put(folder, "logs", "usage.csv", 0.03 * vary(), job.id);
    if (/\.java$/.test(job.file)) put(folder, "other", job.file.replace(".java", ".class"), 0.03, job.id);
    if (job.state !== "done") put(folder, "other", "recovery.mph", (job.model || 60) * 0.35 * vary(), job.id);
    put(folder, "other", "status.txt", 0.001, job.id);
  }

  const kept = (folder) => folder.files.filter((f) => !f.deletedAt);
  const jobsOf = (folder) => sim.jobs.filter((j) => (j.batch || j.id) === folder.id);
  const isOpen = (folder) => jobsOf(folder).some((j) => !isEnded(j));

  function publicFolder(folder) {
    const jobs = jobsOf(folder);
    const files = kept(folder);
    const sizes = Object.fromEntries(CATEGORIES.map((c) => [c, files.filter((f) => f.category === c).reduce((sum, f) => sum + f.mb, 0)]));
    return {
      id: folder.id, name: folder.name, project: folder.project, agent: folder.agent, path: `${sim.machines[0].folder}\\${folder.id}`,
      runs: folder.runs || jobs.length, open: jobs.some((j) => !isEnded(j)),
      endedAt: folder.endedAt || Math.max(0, ...jobs.map((j) => j.endedAt || 0)),
      sizes, files: files.length, unfetched: files.some((f) => f.category === "results" && !f.fetched),
    };
  }

  /* Files of the same name from several runs are one entry. */
  function filesIn(id) {
    const folder = sim.folders.find((f) => f.id === id);
    const groups = new Map();
    for (const { category, name, mb } of folder ? kept(folder) : []) {
      const key = `${category}/${name}`;
      const group = groups.get(key) || { category, name, mb: 0, times: 0 };
      group.mb += mb;
      group.times += 1;
      groups.set(key, group);
    }
    return [...groups.values()];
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

  function step(seconds) {
    sim.now += seconds;
    for (const machine of sim.machines) if (machine.online) machine.lastSeen = sim.now;
    for (const job of sim.jobs.filter(isActive)) if (machineOf(job.run.machine).online) advance(job, sim.now);
    if (!sim.paused) {
      for (const job of planQueue(sim.now)) if (job.plan && job.plan.start <= sim.now) start(job, job.plan, sim.now);
    }
    planQueue(sim.now);
    agentsFetch();
    if (sim.goesOn && !sim.paused && waitingJobs().length < FEW_WAITING) handInNext();
    for (const folder of sim.folders) folder.files = folder.files.filter((f) => !f.deletedAt || sim.now - f.deletedAt < UNDO_FOR);
    const old = sim.jobs.filter((j) => isEnded(j) && submission(j).every(isEnded)).sort((a, b) => b.endedAt - a.endedAt).slice(ENDED_SHOWN);
    if (old.length) forget(old);
  }

  /* An old job leaves the list. Its folder stays. */
  function forget(jobs) {
    for (const job of jobs) {
      const folder = sim.folders.find((f) => f.id === (job.batch || job.id));
      if (folder) Object.assign(folder, { runs: jobsOf(folder).length, endedAt: Math.max(folder.endedAt || 0, job.endedAt) });
    }
    sim.jobs = sim.jobs.filter((j) => !jobs.includes(j));
  }

  // ------------------------------------------------------------------ state for the panel

  function logOf(job) {
    if (!job.run) return [];
    const time = job.endedAt || sim.now;
    const finished = Math.floor(solved(job, time) * job.steps);
    const lines = [`${job.file.replace(/\.java$/, ".class")} ${job.params.map(([name, value]) => `${name}="${value}"`).join(" ")}`];
    if (time - job.run.start < BUILD) return lines.concat("Building the geometry and the mesh");
    lines.push(`${job.unknowns.toLocaleString("en-US")} unknowns`);
    for (let n = Math.max(1, finished - 3); n <= finished; n++) lines.push(`${job.word} ${n} of ${job.steps}: ${(job.run.step * (0.96 + ((n * 37) % 9) / 100)).toFixed(1)} s`);
    if (job.state === "failed") lines.push(`Error: ${job.error}`);
    if (job.state === "done") lines.push(`Finished, ${count(job.results.length, "file")} written and checked`);
    return lines;
  }

  function publicJob(job) {
    const { run, plan } = job;
    const time = job.endedAt || sim.now;
    const at = run || (job.state === "waiting" && plan) || {};
    const share = run ? solved(job, time) : 0;
    const building = run && time - run.start < BUILD;
    return {
      id: job.id, batch: job.batch, name: job.name, project: job.project, agent: job.agent, file: job.file, params: job.params, own: job.own,
      state: job.state, paused: job.paused, priority: job.priority, order: job.order, keepModel: job.model ? job.keepModel : null,
      set: Object.assign({}, job.set), machine: at.machine || null, cores: at.cores || null, memory: at.memory || null, gpu: Boolean(at.gpu), canUseGpu: Boolean(job.gpuStep),
      start: at.start || null, end: job.endedAt || at.end || null,
      percent: job.state === "done" ? 100 : Math.min(99, Math.floor(share * 100)),
      step: { word: job.word, done: Math.floor(share * job.steps), total: job.steps },
      stage: !isActive(job) ? "" : job.state === "stopping" ? "Stopping" : building ? "Building the mesh" : share >= 1 ? "Checking the files" : "",
      inUse: isActive(job) ? { memory: job.peak * (building ? 0.3 : 0.92 + 0.08 * share), cores: run.cores * (building ? 0.2 : run.gpu ? 0.4 : 0.72) } : null,
      why: job.why, error: job.error || "",
      warning: job.slow && isActive(job) && share > 0.2 ? `Slow: ${run.step.toFixed(0)} s per ${job.word.toLowerCase()}, usually ${run.usual.toFixed(0)} s.` : "",
      log: logOf(job), endedAt: job.endedAt, toldAt: job.toldAt,
    };
  }

  function publicMachine(machine) {
    const active = activeOn(machine.id).map(publicJob);
    const sum = (key) => active.reduce((total, j) => total + j.inUse[key], 0);
    const wave = 1 + 0.15 * Math.sin(sim.now / 90 + machine.cores);
    return Object.assign({}, machine, {
      use: { cores: machine.online ? sum("cores") : 0, memory: machine.online ? sum("memory") : 0, gpu: active.some((j) => j.gpu) },
      others: { cores: machine.others.cores * wave, memory: machine.others.memory },
    });
  }

  const snapshot = () => JSON.parse(JSON.stringify({
    now: sim.now, paused: sim.paused, machines: sim.machines.map(publicMachine), projects: sim.projects, batches: sim.batches,
    jobs: sim.jobs.map(publicJob), folders: sim.folders.map(publicFolder),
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
      back.forEach(({ job, was }) => Object.assign(job, was));
      return back.length ? "Undone." : "Too late: already started.";
    });
  }

  const SETTINGS = ["machine", "cores", "memory", "gpu"];

  /* Changes that can be tried out before they are made. */
  const changes = {
    set(command) {
      const jobs = find(command.jobs).filter((j) => j.state === "waiting");
      if (!jobs.length) return { ok: false, message: "A running job keeps its settings." };
      jobs.forEach((job) => {
        for (const key of SETTINGS) if (key in command) job.set[key] = command[key];
        if (command.priority) job.priority = command.priority;
      });
      const words = [
        "machine" in command ? (command.machine ? `on ${machineOf(command.machine).name}` : "on any computer") : "",
        "cores" in command ? (command.cores ? count(command.cores, "core") : "cores chosen by the runner") : "",
        "memory" in command ? (command.memory ? `${command.memory} GB` : "memory chosen by the runner") : "",
        "gpu" in command ? { on: "with the GPU", off: "without the GPU" }[command.gpu] || "GPU if it helps" : "",
        command.priority ? `priority ${command.priority}` : "",
      ];
      return { ok: true, message: `${who(jobs)}: ${words.filter(Boolean).join(", ")}.` };
    },
    /* A job keeps its priority where that fits between its new neighbours, else it takes the nearest. */
    move(command) {
      const moved = find(command.jobs).filter((j) => j.state === "waiting").sort(queueOrder);
      if (!moved.length) return { ok: false, message: "A running job cannot be moved." };
      const rest = waitingJobs().filter((j) => !moved.includes(j));
      const place = (id) => rest.findIndex((j) => j.id === id);
      const at = command.first ? 0 : command.before ? place(command.before) : command.after ? place(command.after) + 1 : rest.filter((j) => queueOrder(j, moved[0]) < 0).length;
      const lowest = rest[at] ? rank(rest[at].priority) : 0;
      const highest = rest[at - 1] ? rank(rest[at - 1].priority) : LEVELS.length - 1;
      for (const job of moved) {
        job.priority = LEVELS[Math.min(highest, Math.max(lowest, rank(job.priority)))];
        if ("machine" in command) job.set.machine = command.machine;
      }
      rest.slice(0, at).concat(moved, rest.slice(at)).forEach((job, i) => { job.order = i; });
      const where = command.first ? "to the front" : command.before ? `before ${command.before}` : command.after ? `after ${command.after}` : "";
      return { ok: true, message: `${who(moved)} moved${where ? ` ${where}` : ""}${command.machine ? ` on ${machineOf(command.machine).name}` : ""}.` };
    },
  };

  const actions = {
    pause({ jobs: ids, paused }) {
      const jobs = find(ids).filter((j) => j.state === "waiting" && j.paused !== paused);
      if (!jobs.length) return { ok: false, message: "Only waiting jobs can be paused." };
      const undo = rememberJobs(jobs);
      jobs.forEach((j) => { j.paused = paused; });
      return { ok: true, message: `${who(jobs)} ${paused ? "paused" : "may start again"}.`, undo };
    },
    stop({ jobs: ids, keep, note }) {
      const waiting = find(ids).filter((j) => j.state === "waiting");
      const running = find(ids).filter((j) => j.state === "running");
      const undo = waiting.length ? rememberJobs(waiting) : null;
      waiting.forEach((j) => { ended(j, "stopped", sim.now); j.why = note ? `Removed: ${note}` : "Removed before it started."; });
      running.forEach((j) => Object.assign(j, { state: "stopping", keep, stopAt: sim.now + (keep ? 30 : 0), why: note ? `Stopped: ${note}` : "Stopped by you." }));
      return { ok: true, message: [running.length ? `Stopping ${who(running)}` : "", waiting.length ? `${who(waiting)} removed` : ""].filter(Boolean).join(", ") + ".", undo };
    },
    again({ jobs: ids }) {
      const old = find(ids).filter(isEnded);
      const made = old.map((job) => add(Object.assign({}, job, {
        id: `J${sim.nextId++}`, batch: null, state: "waiting", run: null, endedAt: null, toldAt: null, error: "", why: "", fails: null, slow: false,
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
    machine(command) {
      const machine = machineOf(command.machine);
      const keys = ["coreLimit", "memoryLimit", "gpuAllowed", "diskKeep", "paused", "name", "address", "comsol", "folder"].filter((key) => key in command);
      if (command.diskKeep >= machine.diskTotal) return { ok: false, message: `The disk of ${machine.name} has only ${machine.diskTotal.toLocaleString("en-US")} GB.` };
      const before = Object.fromEntries(keys.map((key) => [key, machine[key]]));
      Object.assign(machine, Object.fromEntries(keys.map((key) => [key, command[key]])));
      const say = {
        coreLimit: () => `COMSOL may use ${count(machine.coreLimit, "core")} on ${machine.name}.`,
        memoryLimit: () => `COMSOL may use ${machine.memoryLimit} GB on ${machine.name}.`,
        gpuAllowed: () => `COMSOL ${machine.gpuAllowed ? "may use" : "leaves"} the GPU of ${machine.name}${machine.gpuAllowed ? "" : " alone"}.`,
        diskKeep: () => `${machine.diskKeep} GB stay free on ${machine.name}.`,
        paused: () => (machine.paused ? `${machine.name} takes no new jobs.` : `${machine.name} takes jobs again.`),
        name: () => `Now called ${machine.name}.`,
        address: () => `${machine.name} is reached at ${machine.address}.`,
        comsol: () => `COMSOL on ${machine.name}: ${machine.comsol}`,
        folder: () => `Jobs on ${machine.name} run in ${machine.folder}`,
      };
      return { ok: true, message: say[keys[0]](), undo: remember(() => { Object.assign(machine, before); return "Undone."; }) };
    },
    /* The engine connects, installs its part there and reads what the computer has. */
    connect({ name, address }) {
      if (!/^[\w.@:-]+$/.test(address)) return { ok: false, message: `No answer from ${address}. Try the same address in a terminal: ssh ${address}` };
      const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
      if (machineOf(id)) return { ok: false, message: `There already is a computer called ${name}.` };
      sim.machines.push({
        id, name, address, system: "Ubuntu 24.04", chip: "Threadripper 7970X", cores: 32, coreLimit: 32, memory: 128, memoryLimit: 102, speed: 1.05,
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
    clean({ folders: ids, categories }) {
      const files = sim.folders.filter((f) => ids.includes(f.id) && !isOpen(f)).flatMap(kept).filter((f) => categories.includes(f.category));
      const freed = files.reduce((sum, f) => sum + f.mb, 0);
      files.forEach((f) => { f.deletedAt = sim.now; });
      sim.machines[0].disk += freed / 1000;
      return {
        ok: true, message: `${size(freed)} deleted from ${count(ids.length, "folder")}.`,
        undo: remember(() => {
          files.forEach((f) => { f.deletedAt = null; });
          sim.machines[0].disk -= freed / 1000;
          return `${size(freed)} brought back.`;
        }),
      };
    },
    reveal({ folder }) {
      const { path } = publicFolder(sim.folders.find((f) => f.id === folder));
      return { ok: true, message: `The app opens ${path} here.` };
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

  /* Try a change, read the plan it leads to, and put everything back. */
  function preview(command) {
    const before = waitingJobs().map((job) => ({ job, was: { set: Object.assign({}, job.set), priority: job.priority, order: job.order } }));
    const order = before.map(({ job }) => job.id).join();
    const result = changes[command.action](command);
    const jobs = Object.fromEntries(planQueue(sim.now).map((j) => [j.id, Object.assign({ priority: j.priority, why: j.why }, { plan: j.plan })]));
    const changed = waitingJobs().map((j) => j.id).join() !== order || before.some(({ job, was }) => job.priority !== was.priority || SETTINGS.some((key) => job.set[key] !== was.set[key]));
    before.forEach(({ job, was }) => Object.assign(job, was));
    planQueue(sim.now);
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
      batch: null, own: [], inputs: [], state: "waiting", paused: false, priority: "normal", set: { machine: null, cores: null, memory: null, gpu: null },
      run: null, plan: null, why: "", error: "", slow: false, fails: null, endedAt: null, toldAt: null, keepModel: false,
    }, fields, { order: sim.nextOrder++ });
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
      const file = (category, name, mb) => folder.files.push({ category, name, mb: mb * (0.7 + random() * 0.6), run: null, fetched: i > 2 || random() > 0.5, deletedAt: null });
      file("original", model.file, 0.02);
      model.inputs.forEach(([name, mb]) => file("original", name, mb));
      for (let r = 0; r < model.runs; r++) {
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
    start(job, at(job, machine, gpu), sim.now - ago);
    advance(job, sim.now);
    return job;
  }

  function afternoon() {
    const bend = add(Object.assign({}, STACK, { name: "Layer stack, bending", file: "layer_stack.mph", inputs: [["layer_stack.mph", 34]], fails: 0.9 }));
    const coarse = add(Object.assign({}, COVER, { name: "Fan cover, coarse sweep", steps: 16, work: 130, gpuStep: 0, params: [["mesh", "rough"], ["ribs", "on, off"], ["freq", "90 to 290 Hz"]], model: 90, keepModel: false }));
    const dense = add(Object.assign({}, COVER));
    const blades = addBatch("Blade modes, gap sweep", BLADES, alone("gap", series(24, 0.4, 0.05, 2, " mm")));
    const clips = addBatch("Clip stiffness, gap and width", CLIP, crossed("gap", ["0.4 mm", "0.6 mm", "0.8 mm"], "width", ["8 mm", "10 mm", "12 mm", "14 mm"]));
    began(coarse, "win", 2700);
    began(bend, "mac", 2300);
    [1980, 1960, 1940].forEach((ago, i) => began(blades[i], "mac", ago));
    began(dense, "win", 1130, true);
    for (let i = 3; i < 12; i++) began(blades[i], "mac", sim.now - blades[i - 3].run.end);
    clips[1].slow = true;
    clips[4].fails = 0.4;
    began(clips[0], "win", 1050);
    began(clips[1], "win", sim.now - clips[0].run.end);
    add(Object.assign({}, MODES, { priority: "high" }));
    add(Object.assign({}, MOUNT));
    add(Object.assign({}, FULL));
    addBatch("Layer stack, 10 layouts", STACK, layouts(10, 1));
    add(Object.assign({}, IMAGES, { priority: "low" }));
  }

  function load(scene) {
    const now = Date.now() / 1000;
    undoLog.clear();
    silent = false;
    sim = {
      now, wall: performance.now(), random: seeded(26), nextId: 139, nextOrder: 1000, undoNumber: 0, nextBatch: 0, goesOn: scene !== "empty",
      paused: false, projects: ["fan-noise", "snap-clip", "motor-mount", "layer-stack"], jobs: [], batches: [], folders: [],
      machines: [
        {
          id: "win", name: "Windows", address: null, system: "Windows 11", chip: "Core i9", cores: 24, coreLimit: 24, memory: 64, memoryLimit: 52, speed: 1,
          gpu: { name: "RTX 4090", memory: 24, speed: 1 }, gpuAllowed: true, disk: 1249, diskTotal: 1860, diskKeep: 50, others: { cores: 0.9, memory: 9 },
          comsol: "C:\\Program Files\\COMSOL\\COMSOL64\\Multiphysics", version: "6.4", folder: "D:\\comsol-jobs", online: true, paused: false, lastSeen: now,
        },
        {
          id: "mac", name: "Mac", address: "mac", system: "macOS 26", chip: "M5 Pro", cores: 18, coreLimit: 12, memory: 48, memoryLimit: 36, speed: 1.35,
          gpu: null, gpuAllowed: false, disk: 212, diskTotal: 994, diskKeep: 20, others: { cores: 2.4, memory: 11 },
          comsol: "/Applications/COMSOL64/Multiphysics", version: "6.4", folder: "~/comsol-jobs", online: true, paused: false, lastSeen: now,
        },
      ],
    };
    olderFolders();
    if (scene !== "empty") afternoon();
    step(1);
  }

  load(new URLSearchParams(location.hash.slice(1)).get("scene") || "");
  setInterval(() => {
    const wall = performance.now();
    const passed = Math.min(5, (wall - sim.wall) / 1000);
    sim.wall = wall;
    if (silent) return;
    step(passed * SPEED);
    publish();
  }, TICK);

  window.runnerFeed = {
    subscribe(listener) {
      listeners.add(listener);
      listener(snapshot());
    },
    async send(command) {
      if (silent && command.action !== "engine") return { ok: false, message: "The engine does not answer." };
      if (command.action === "connect" || command.action === "check") await new Promise((resolve) => setTimeout(resolve, 1200));
      const result = run(command);
      planQueue(sim.now);
      publish();
      return result;
    },
    preview: async (command) => preview(command),
    files: async (id) => filesIn(id),
  };

  /* Everything on the page is made up as long as this file is loaded, so the page says so. */
  document.querySelector("nav").after(Object.assign(document.createElement("p"), { className: "simulated", textContent: "Simulated data" }));

  /* For trying out situations from the console of the browser. */
  window.sample = {
    load(scene) { load(scene); publish(); },
    silence() { silent = true; },
    offline(id, away) { machineOf(id).online = !away; },
    pass(seconds) { for (let left = seconds; left > 0; left -= 5) step(Math.min(5, left)); publish(); },
    sim: () => sim,
  };
})();
