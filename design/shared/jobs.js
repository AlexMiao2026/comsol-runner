/* Both pages use the same job keys, including interrupted attempts and groups of waiting runs. */
(function () {
  "use strict";

  const { isActive, isWaiting, machineOf, gb, plural } = panel;
  const PRIORITY = { cutoff: "Cutoff", high: "High", medium: "Mid", low: "Low" };
  const STATUS = { running: "Running", stopping: "Stopping", waiting: "Queued", paused: "Paused", done: "Done", failed: "Failed", stopped: "Stopped" };
  const HUES = 5;
  const selections = [];

  const jobOf = (id) => panel.jobs.get(id);
  panel.runtime = job => job.replay ? "Replay" : job.python ? "Python" : "COMSOL";
  const displayId = job => job.experiment?.displayId || job.originalId || job.id;
  const jobHint = job => [job.experiment?.displayId, job.label || job.id].filter(Boolean).join(" · ");
  const numeric = new Intl.Collator("en", { numeric: true });
  function experimentOrder(a, b) {
    if (!a.experiment || !b.experiment) return Number(Boolean(b.experiment)) - Number(Boolean(a.experiment));
    return numeric.compare(displayId(a), displayId(b)) || numeric.compare(a.id, b.id);
  }

  function drawGroups(parent, entries, make) {
    const rows = [];
    let previous;
    for (const entry of entries) {
      const experiment = entry.experiment;
      if (experiment && experiment.id !== previous) {
        const { id, taskKey, parameterKey } = experiment;
        rows.push({ id: "experiment:" + id, heading: [id, taskKey, parameterKey].filter(Boolean).join(" · ") });
      }
      previous = experiment?.id;
      rows.push(entry);
    }
    panel.keyed(parent, rows, row => row.id, row => {
      if (!row.heading) return make(row);
      const node = panel.el("h4", { class: "experiment-group" });
      return { node, update(item) { panel.setText(node, item.heading); } };
    });
  }
  const isEnded = (job) => ["done", "failed", "stopped"].includes(job.state);
  const batchOf = (id) => panel.state.batches.find((b) => b.id === id);
  const queueOrder = (a, b) => {
    const levels = Object.keys(PRIORITY);
    return levels.indexOf(a.priority) - levels.indexOf(b.priority) || a.order - b.order;
  };
  // Archived attempts have a separate row key but keep the original job's colour.
  function hueOf(job) {
    const number = /^J(\d+)(?:\.(\d+))?$/.exec(job.originalId || job.id);
    if (!number) return "hue-5";
    return `hue-${(Number(number[1]) + Number(number[2] || 1) + HUES - 2) % HUES}`;
  }

  function span(seconds) {
    const minutes = Math.round(seconds / 60);
    if (minutes < 1) return "under 1 min";
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  }

  panel.collectJobs = () => {
    const { jobs, timeline } = panel.state;
    const all = new Map();
    // Match the simulator's live timestamps to the millisecond precision of saved attempts.
    for (const item of jobs) {
      const job = { ...item };
      const machine = machineOf(job.machine);
      if (isActive(job) && machine?.online === false) job.lastSeen = Math.min(machine.lastSeen, panel.state.now);
      all.set(job.id, job);
      if (job.start != null) job.start = Math.round(job.start * 1000) / 1000;
      if (job.endedAt != null) job.endedAt = Math.round(job.endedAt * 1000) / 1000;
      // Only samples from this attempt count. A memory reservation is not a measurement.
      const previous = panel.jobs?.get(job.id);
      if (job.start != null && previous?.start === job.start) job.peakRam = previous.peakRam;
      if (job.inUse) job.peakRam = Math.max(job.peakRam ?? 0, job.inUse.memory);
    }
    for (const run of timeline.runs) {
      if (!run.source && all.has(run.id)) {
        const { machineName, machineCores, system } = run;
        Object.assign(all.get(run.id), { machineName, machineCores, system });
        continue;
      }
      const id = run.source ? JSON.stringify([run.source, run.id]) : run.id;
      all.set(id, {
        ...run, id, originalId: run.id, label: [run.id, run.source].filter(Boolean).join(" · "), archive: true,
        agent: panel.runtime(run), file: "", params: [], own: [],
        start: run.startMs === null ? null : run.startMs / 1000, endedAt: run.endMs / 1000,
        error: "", warning: "", why: "", percent: run.state === "done" ? 100 : 0,
      });
    }
    panel.jobs = all;
    panel.nextUp = new Map(window.sampleEngine.nextUp().map((item) => [item.id, item]));
    panel.entries = entriesNow();
    for (const selection of selections) {
      if (selection.open) selection.select(selection.run || selection.open);
    }
  };

  /* A waiting batch shares a row only while all its members share a priority and target. */
  function entriesNow() {
    const batches = new Map();
    const groups = [];
    for (const job of panel.jobs.values()) {
      if (isWaiting(job) && job.batch && !job.restartAfter && !job.experiment) {
        if (!batches.has(job.batch)) batches.set(job.batch, []);
        batches.get(job.batch).push(job);
      } else groups.push([job]);
    }
    for (const jobs of batches.values()) {
      if (jobs.some((j) => j.priority !== jobs[0].priority || j.set.machine !== jobs[0].set.machine)) {
        for (const job of jobs) groups.push([job]);
      } else groups.push(jobs);
    }
    const entries = groups.map((jobs) => {
      const first = jobs[0];
      const active = jobs.filter(isActive);
      const waiting = jobs.filter(isWaiting).sort(queueOrder);
      const batch = jobs.length > 1;
      const id = batch ? first.batch : first.id;
      const state = waiting.length && waiting.every((j) => j.paused) ? "paused" : first.state;
      return { ...first, id, jobs, active, waiting, state, batch, name: batch ? batchOf(id).name : first.name };
    });
    const active = entries.filter((e) => e.active.length);
    const waiting = entries.filter((e) => e.waiting.length).sort((a, b) => queueOrder(a.waiting[0], b.waiting[0]));
    const ended = entries.filter(isEnded).sort((a, b) => b.endedAt - a.endedAt);
    return [...active, ...waiting, ...ended];
  }

  function makeSelection() {
    const selection = {
      open: null,
      run: null,
      select(id) {
        const entry = panel.entries.find((e) => e.id === id || e.jobs.some((j) => j.id === id));
        selection.open = entry?.id ?? null;
        selection.run = entry && id !== entry.id ? id : null;
      },
    };
    selections.push(selection);
    return selection;
  }

  function matchesExperiment(experiment, word) {
    if (!experiment) return false;
    const { id, projectCode, displayId } = experiment;
    return [projectCode, id.split(".")[0], id.slice(0, id.lastIndexOf(".")), id, displayId]
      .some(value => value.toLowerCase() === word);
  }

  function matchesText(entry, text) {
    if (!text) return true;
    const words = [entry.id, entry.name, entry.label, entry.project, entry.agent, panel.runtime(entry), STATUS[entry.state],
      entry.experiment?.taskKey, entry.experiment?.parameterKey, entry.experiment?.machineCode,
      PRIORITY[entry.priority], machineOf(entry.machine || entry.set?.machine)?.name,
      ...entry.jobs.flatMap((j) => [j.id, j.file, ...j.params.flat()])].join(" ").toLowerCase();
    return text.toLowerCase().split(/\s+/).every(word => matchesExperiment(entry.experiment, word) || words.includes(word));
  }

  function resources(entry) {
    const plan = panel.nextUp.get(entry.id);
    const request = isWaiting(entry) || entry.state === "paused" ? entry.set : null;
    const cores = request?.cores || entry.cores || plan?.cores;
    const memory = request?.memory || entry.memory || plan?.memory;
    const machine = request?.machine || entry.machine;
    return {
      machine: entry.machineName || machineOf(machine)?.name || machine || (request ? "Any" : "—"),
      cores: cores ? plural(cores, "core") : request ? "Auto" : "—",
      memory: memory ? gb(memory) : request ? "Auto" : "—",
      gpu: entry.python ? "—" : request ? ({ on: "On", off: "Off" }[request.gpu] || "Auto")
        : entry.start == null || entry.gpu == null ? "—" : entry.gpu ? "On" : "Off",
    };
  }

  const timestamp = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });
  function times(entry) {
    const { start, endedAt } = entry;
    const format = (t) => t == null ? "—" : timestamp.format(t * 1000);
    const full = (t) => t == null ? "—" : panel.day(t) + " " + format(t);
    const seconds = start == null ? null : Math.max(0, Math.floor((endedAt ?? entry.lastSeen ?? panel.state.now) - start));
    const two = (n) => String(n).padStart(2, "0");
    const hours = seconds >= 3600 ? Math.floor(seconds / 3600) + ":" : "";
    const elapsed = seconds == null ? "—" : hours + two(Math.floor(seconds / 60) % 60) + ":" + two(seconds % 60);
    return { start: format(start), end: format(endedAt), elapsed, hint: full(start) + " – " + (entry.lastSeen ? "Last seen " + full(entry.lastSeen) : full(endedAt)) };
  }

  Object.assign(panel, { PRIORITY, STATUS, makeSelection, jobOf, isEnded, hueOf, span, matchesText, resources, times,
    displayId, jobHint, matchesExperiment, experimentOrder, drawGroups });
})();
