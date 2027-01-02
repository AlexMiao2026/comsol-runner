/* Active jobs, editable waiting jobs and finished runs share a single table. */
(function () {
  "use strict";

  const { $, el, icon, button, setText, redraw, keyed, isActive, isWaiting, isEnded, machineOf, plural,
    send, choice, PRIORITY, CORES, hueOf } = panel;
  const queue = panel.page("queue");
  const { view, matches, selection } = queue;
  let lit = null;

  function drawList() {
    const all = panel.entries;
    const shown = all.filter(entry => matches(entry));
    const active = shown.filter((entry) => entry.active.length);
    const waiting = shown.filter((entry) => entry.waiting.length);
    const ended = shown.filter(isEnded);
    waiting.forEach((entry, i) => {
      entry.place = i + 1;
      entry.boundary = i > 0 && entry.priority !== waiting[i - 1].priority;
    });
    for (const id of view.ticked) if (!all.some((entry) => entry.id === id && entry.waiting.length)) view.ticked.delete(id);
    function group(name, entries, count = entries.length) {
      const button = $("toggle-" + name);
      const collapsed = view.collapsed.has(name);
      const region = $(button.getAttribute("aria-controls"));
      region.hidden = collapsed;
      button.setAttribute("aria-expanded", String(!collapsed));
      setText(button, (collapsed ? "▸ " : "▾ ") + name[0].toUpperCase() + name.slice(1) + " · " + count);
      keyed(name === "finished" ? $("ended-rows") : region, collapsed ? [] : entries, (e) => e.id, makeRow);
    }
    group("running", active, active.reduce((n, e) => n + e.active.length, 0));
    group("queued", waiting, waiting.reduce((n, e) => n + e.waiting.length, 0));
    group("finished", ended);
    queue.waitingRows = new Map(waiting.map((entry) => [entry.id, entry]));
    $("older-runs").hidden = panel.state.timeline.runs.length >= panel.state.timeline.total;
    $("no-ended").hidden = Boolean(ended.length);
    drawBulk(view.collapsed.has("queued") ? [] : waiting);
  }

  // ------------------------------------------------------------------ one row

  const toggle = (set, id) => (set.has(id) ? set.delete(id) : set.add(id));
  const waitingIds = (id) => panel.entries.find((e) => e.id === id).waiting.map((j) => j.id);

  function drawResources(entry, fields, texts) {
    const { waiting, priority } = entry;
    const values = panel.resources(entry);
    for (const [key, field] of Object.entries(fields)) {
      const editable = queue.editable(waiting, key);
      (field.wrapper || field.node).hidden = !editable;
      texts[key].hidden = Boolean(editable);
      if (editable) continue;
      if (key === "priority") redraw(texts[key], priority, () => panel.priorityLabel(priority));
      else if (key === "machine") {
        const machine = machineOf(entry.machine);
        redraw(texts[key], [values.machine, machine?.system], () => [machine && panel.machineIcon(machine), values.machine]);
      } else setText(texts[key], key === "cores" && entry.cores ? String(entry.cores) : key === "gpu" && waiting.length ? "—" : values[key]);
    }
    if (waiting.length) {
      panel.updateFields(fields, waiting);
      for (const key of ["machine", "cores", "memory", "gpu"]) {
        const field = fields[key].node;
        field.title = field.selectedOptions[0]?.text || "";
      }
    }
  }

  function drawPreview(node, entry) {
    const selected = entry.jobs.find((job) => job.id === selection.run);
    const job = selected || entry;
    const jobs = selected ? [selected] : entry.jobs;
    const files = [...new Set(jobs.map((j) => j.file).filter(Boolean))].join(", ");
    const params = [...new Set(jobs.map((j) => j.params.map(([k, v]) => k + "=" + v).join(", ")))].join(" · ");
    const progress = job.stage || (isActive(job) && job.step && `${job.step.word} ${job.step.done} of ${job.step.total}`);
    const fields = [
      ["File", files || job.label || job.name],
      ["Runtime", panel.runtime(job)],
      ["Retry", jobs.length === 1 && (jobs[0].retries ?? 1 ? (jobs[0].retriesUsed ?? 0) + "/" + (jobs[0].retries ?? 1) : "Off")],
      ["Peak RAM", Number.isFinite(job.peakRam) ? panel.gb(job.peakRam) : "Unavailable"],
      ["Peak Commit", Number.isFinite(job.peakCommit) ? panel.gb(job.peakCommit) : "Unavailable"],
      ["Live RAM", isActive(job) && (job.inUse ? panel.gb(job.inUse.memory) : "Unavailable")],
      ["Live Commit", isActive(job) && (Number.isFinite(job.inUse?.commit) ? panel.gb(job.inUse.commit) : "Unavailable")],
      ["RAM requested", job.set && (job.set.memory ? panel.gb(job.set.memory) : "Auto")],
      ["RAM at start", job.start && (job.initialMemory ? panel.gb(job.initialMemory) : "Unavailable")],
      ["RAM booked", job.memory && panel.gb(job.memory)],
      ["Progress", progress],
      ["Run", job.experiment ? panel.jobHint(job) : selected?.id],
      ["Parameters", params],
      ["Note", job.error || job.warning || job.why],
    ].filter(([, value]) => value);
    redraw(node, fields, () => fields.map(([label, value]) =>
      el("span", { title: label + " · " + value }, el("small", null, label), value)));
  }

  function makeRow({ id }) {
    const tick = el("input", { type: "checkbox", on: { change: () => { toggle(view.ticked, id); panel.draw(); } } });
    const grip = button("", "grip", () => queue.showPriority(grip));
    grip.title = "Drag or use the arrow keys to move. Click to set priority.";
    grip.setAttribute("aria-haspopup", "menu");
    const project = el("div", { class: "c-project", role: "cell" });
    const runtime = el("div", { class: "c-runtime", role: "cell" });
    const number = el("code");
    const title = el("b");
    const opener = el("button", { type: "button", class: "name", on: { click: () => queue.open(id) } }, title);
    const fields = panel.makeFields();
    const texts = {};
    const times = ["start", "end", "elapsed"].map(() => el("div", { class: "c-time", role: "cell" }));
    times[2].classList.add("elapsed");
    const status = el("div", { class: "status" });
    const resume = button("Resume", "small", () => send({ action: "pause", jobs: waitingIds(id), paused: false }));
    const progress = el("div", { class: "progress", role: "cell" }, status, resume);
    const act = el("button", { type: "button", class: "act", on: { click: () => actOn(id) } });
    const inspect = button("↗", "inspect", () => queue.inspect(id));
    inspect.title = "Open in Jobs";
    const preview = el("div", { class: "job-preview", role: "cell" });
    const cells = el("div", {
      class: "cells",
      on: { click: (event) => { if (!event.target.closest("button, select, input")) queue.open(id); } },
    },
    el("div", { role: "cell" }, grip),
    el("div", { class: "c-tick", role: "cell" }, tick),
    el("div", { class: "c-id", role: "cell" }, number),
    el("div", { class: "c-name", role: "cell" }, opener), project, runtime,
    Object.entries(fields).map(([key, field]) => {
      texts[key] = el("span");
      return el("div", { class: "c-" + key, role: "cell" }, field.wrapper || field.node, texts[key]);
    }),
    progress, ...times, el("div", { class: "c-act", role: "cell" }, act, inspect));
    const headings = document.querySelectorAll("#list .head > div");
    Array.from(cells.children).forEach((cell, i) => cell.dataset.label = headings[i].textContent);
    const node = el("div", { class: "row", role: "row", "data-id": id, on: { pointerenter: () => queue.light(id), pointerleave: () => queue.light(null) } }, cells, preview);

    return {
      node,
      update(entry) {
        const { jobs, active, waiting, state } = entry;
        const isOpen = selection.open === id;
        node.className = ["row", hueOf(jobs[0]), state, isOpen ? "opened" : "", lit === id || jobs.some((j) => j.id === lit) ? "lit" : ""].filter(Boolean).join(" ");
        tick.hidden = !waiting.length;
        tick.checked = view.ticked.has(id);
        tick.setAttribute("aria-label", `Tick ${id}`);
        node.classList.toggle("boundary", Boolean(entry.boundary));
        grip.hidden = !waiting.length;
        if (waiting.length) grip.setAttribute("aria-label", `Move ${id}, place ${entry.place}, or set priority`);
        setText(project, entry.project);
        project.title = entry.project;
        setText(runtime, panel.runtime(entry));
        number.title = panel.jobHint(entry);
        setText(number, panel.displayId(entry));
        setText(title, entry.name);
        const files = [...new Set(jobs.map((j) => j.file).filter(Boolean))];
        opener.title = [entry.name, panel.runtime(entry), ...files, entry.project, entry.agent].filter(Boolean).join(" · ");
        opener.setAttribute("aria-expanded", String(isOpen));
        opener.setAttribute("aria-label", "Preview " + entry.name);
        inspect.setAttribute("aria-label", "Open " + entry.name + " in Jobs");
        preview.hidden = !isOpen;
        if (isOpen) drawPreview(preview, entry);
        drawResources(entry, fields, texts);
        const timing = panel.times(entry);
        times.forEach((cell, i) => {
          setText(cell, [timing.start, timing.end, timing.elapsed][i]);
          cell.title = timing.hint;
        });
        const next = waiting.map((j) => panel.nextUp.get(j.id)).filter(Boolean);
        progress.title = [entry.stage || entry.why, ...next.map((plan) => plan.id + " could run next on " + (machineOf(plan.machine)?.name || plan.machine))].filter(Boolean).join("\n");
        drawProgress(status, entry);
        resume.hidden = state !== "paused";
        resume.title = waiting[0]?.priority === "cutoff" ? "May interrupt lower-priority jobs on " + (machineOf(waiting[0].set.machine)?.name || "one eligible computer") : "Allow this job to start";
        resume.setAttribute("aria-label", "Resume " + id);

        const [shape, label] = active.length ? ["stopped", `Stop ${id}`] : waiting.length ? ["remove", `Remove ${id} from the queue`] : ["again", `Run ${id} again`];
        redraw(act, shape, () => icon(shape));
        act.hidden = Boolean(entry.archive) || (active.length > 0 && !active[0].canStop);
        act.title = label;
        act.setAttribute("aria-label", label);
      },
    };
  }

  function actOn(id) {
    const entry = panel.entries.find((e) => e.id === id);
    if (entry.active.length || entry.waiting.length) panel.askStop(entry.jobs.map((j) => j.id));
    else send({ action: "again", jobs: entry.jobs.filter(isEnded).map((j) => j.id) });
  }

  function drawProgress(node, entry) {
    const { state, jobs, waiting, lastSeen } = entry;
    const warning = jobs.map((job) => job.warning || job.error).find(Boolean);
    const percent = isActive(entry) ? entry.percent : null;
    const label = lastSeen ? "Last seen" : panel.STATUS[state];
    const paused = waiting.filter((job) => job.paused).length;
    const count = entry.batch ? " · " + plural(waiting.length, "run") + (paused && paused < waiting.length ? ", " + paused + " paused" : "") : "";
    const shape = lastSeen ? "waiting" : state === "stopping" ? "stopped" : state;
    const value = waiting.length ? "#" + entry.place : percent != null ? percent + "%" : "";
    node.classList.toggle("last-seen", Boolean(lastSeen));
    redraw(node, [shape, label, count, value, warning], () => [
      el("p", null, icon(shape), el("span", null, label + count), el("b", null, value)),
      percent != null && el("div", { class: "bar" }, el("i", { style: 'width:' + percent + '%' })),
      warning && el("p", { class: entry.error ? "bad" : "warn", title: warning }, warning),
    ]);
  }

  // ------------------------------------------------------------------ several at once

  const bulk = {
    priority: choice("Priority of the ticked jobs", (value) => ({ priority: value })),
    machine: choice("Computer of the ticked jobs", (value) => ({ machine: value === "auto" ? null : value })),
    cores: choice("Cores of the ticked jobs", (value) => ({ cores: value === "auto" ? null : Number(value) })),
  };
  const tickedJobs = () => panel.entries.filter((e) => view.ticked.has(e.id)).flatMap((e) => e.waiting);
  const bulkIds = (test) => tickedJobs().filter(test).map((j) => j.id);

  const bulkText = el("b");
  $("bulk").append(
    bulkText, bulk.priority.node, bulk.machine.node, bulk.cores.node,
    button("Pause", "small", () => send({ action: "pause", jobs: bulkIds(isWaiting), paused: true })),
    button("Resume", "small", () => send({ action: "pause", jobs: bulkIds(isWaiting), paused: false })),
    button("Stop…", "small danger", () => panel.askStop(bulkIds(() => true))),
    button("Untick all", "small plain", () => { view.ticked.clear(); panel.draw(); }));

  function drawBulk(open) {
    const some = view.ticked.size > 0;
    $("bulk").hidden = !some;
    $("tick-all").checked = open.length > 0 && open.every((e) => view.ticked.has(e.id));
    $("tick-all").indeterminate = some && !$("tick-all").checked;
    $("tick-all").disabled = !open.length;
    if (!some) return;
    const jobs = tickedJobs();
    setText(bulkText, `${view.ticked.size} ticked${jobs.length > view.ticked.size ? `, ${plural(jobs.length, "run")}` : ""}`);
    const most = Math.max(...panel.state.machines.map((m) => m.coreLimit));
    bulk.priority.update([["", "Priority"], ...Object.entries(PRIORITY)], "", jobs);
    bulk.machine.update([["", "Computer"], ["auto", "Any computer"], ...panel.state.machines.map((m) => [m.id, m.name])], "", jobs);
    bulk.cores.update([["", "Cores"], ["auto", "Auto"], ...CORES.filter((n) => n <= most).map((n) => [String(n), plural(n, "core")])], "", jobs);
  }

  $("tick-all").addEventListener("change", (e) => {
    view.ticked = new Set(e.target.checked ? panel.entries.filter((entry) => matches(entry) && entry.waiting.length).map((entry) => entry.id) : []);
    panel.draw();
  });

  // ------------------------------------------------------------------ open and highlight

  Object.assign(queue, {
    drawList,
    light(id) {
      if (lit === id || queue.moving.length) return;
      lit = id;
      panel.draw();
    },
    isLit: (job) => lit !== null && (job.id === lit || job.batch === lit),
  });
})();
