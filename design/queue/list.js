/* The list below the schedule: waiting jobs, ended runs and the selected active run with its parameters, where and how it runs, and how
 * far it is. What still waits can be changed in place. An open entry shows its runs, facts and log. */
(function () {
  "use strict";

  const { $, el, icon, button, setText, redraw, keyed, isActive, isWaiting, machineOf, plural, gb, listed, moment, send } = panel;
  const queue = panel.page("queue");
  const { CORES, PRIORITY, view, jobOf, isEnded, queueOrder, batchOf, hueOf, span, namesOf } = queue;
  const { matches } = queue;
  const MEMORY = [4, 8, 16, 24, 32, 48, 64, 96, 128, 192, 256];
  const SIGNS = { running: "running", done: "done", failed: "failed", stopped: "stopped", paused: "paused" };
  const WORDS = { done: "Done", failed: "Failed", stopped: "Stopped" };
  const PRIORITY_HUE = { cutoff: 3, high: 2, medium: 0, low: "rest" };
  let lit = null; // id of the job, run or batch under the pointer

  // ------------------------------------------------------------------ entries

  /* A waiting batch shares a row only while all its members share a priority and target. */
  function entriesNow() {
    const batches = new Map();
    const groups = [];
    for (const job of queue.jobs.values()) {
      if (isWaiting(job) && job.batch && !job.restartAfter) {
        if (!batches.has(job.batch)) batches.set(job.batch, []);
        batches.get(job.batch).push(job);
      } else groups.push([job]);
    }
    for (const jobs of batches.values()) {
      if (jobs.some((j) => j.priority !== jobs[0].priority || j.set.machine !== jobs[0].set.machine)) {
        for (const job of jobs) groups.push([job]);
      } else groups.push(jobs);
    }
    return groups.map((jobs) => {
      const first = jobs[0];
      const active = jobs.filter(isActive);
      const waiting = jobs.filter(isWaiting).sort(queueOrder);
      const batch = jobs.length > 1;
      const id = batch ? first.batch : first.id;
      const state = active.length ? "running" : waiting.length && waiting.every((j) => j.paused) ? "paused" : first.state;
      return { ...first, id, jobs, active, waiting, state, batch, name: batch ? batchOf(id).name : first.name };
    });
  }

  function drawList() {
    const all = entriesNow();
    if (view.run && all.some((entry) => entry.id === view.run)) { view.open = view.run; view.run = null; }
    if (view.open && !all.some((entry) => entry.id === view.open)) {
      view.open = all.find((entry) => entry.jobs.some((job) => job.id === view.open))?.id || null;
      view.run = null;
    }
    const shown = all.filter(matches);
    const waiting = shown.filter((entry) => entry.waiting.length).sort((a, b) => queueOrder(a.waiting[0], b.waiting[0]));
    const ended = shown.filter(isEnded).sort((a, b) => b.endedAt - a.endedAt);
    waiting.forEach((entry, i) => { entry.place = i + 1; });
    for (const id of view.ticked) if (!all.some((entry) => entry.id === id && entry.waiting.length)) view.ticked.delete(id);
    keyed($("selection"), all.filter((entry) => entry.active.length && entry.id === view.open), (e) => e.id, makeRow);
    keyed($("rows"), waiting, (e) => e.id, makeRow);
    keyed($("ended"), ended, (e) => e.id, makeRow);
    setText($("waiting-count"), "Waiting · " + waiting.reduce((total, e) => total + e.jobs.length, 0));
    setText($("ended-count"), "Ended · " + ended.length);
    $("older-runs").hidden = panel.state.timeline.runs.length >= panel.state.timeline.total;
    $("no-jobs").hidden = Boolean(waiting.length);
    $("no-ended").hidden = Boolean(ended.length);
    setText($("no-jobs"), "No waiting jobs.");
    drawBulk(waiting);
  }

  // ------------------------------------------------------------------ one row

  /* A list to choose from. Its texts may change while it is on the page. */
  function choice(label, run) {
    const node = el("select", { "aria-label": label, on: { change: () => run(node.value) } });
    return {
      node,
      update(options, value) {
        redraw(node, options, () => options.map(([v, text]) => new Option(text, v)));
        if (node.value !== value && document.activeElement !== node) node.value = value;
      },
    };
  }

  /* "0.4, 0.6, 0.8 mm" or "0.40 … 1.55 mm · 24 values" for one parameter in several runs. */
  function rangeText(values, word) {
    const all = [...new Set(values)];
    const unit = all[0].slice(all[0].indexOf(" "));
    const short = all[0].includes(" ") && all.every((v) => v.endsWith(unit)) ? all.map((v, i) => (i < all.length - 1 ? v.slice(0, -unit.length) : v)) : all;
    return all.length < 4 ? short.join(", ") : `${short[0]} … ${short[short.length - 1]} · ${plural(all.length, word)}`;
  }

  const toggle = (set, id) => (set.has(id) ? set.delete(id) : set.add(id));
  const waitingIds = (id) => entriesNow().find((e) => e.id === id).waiting.map((j) => j.id);
  const change = (id, settings) => send(Object.assign({ action: "set", jobs: waitingIds(id) }, settings));

  /* The value that all these jobs have, or "mixed". */
  function common(jobs, read) {
    const values = new Set(jobs.map(read));
    return values.size === 1 ? [...values][0] : "mixed";
  }

  /* A field for what the runner chooses if nobody has fixed it. */
  function setting(options, fixed, planned, unit) {
    const auto = planned === "mixed" || planned === null ? "Auto" : `Auto: ${planned}${unit}`;
    return [["", auto], ...(fixed === "mixed" ? [["mixed", "Different"]] : []), ...options];
  }

  function makeRow({ id }) {
    const tick = el("input", { type: "checkbox", on: { change: () => { toggle(view.ticked, id); panel.draw(); } } });
    const sign = el("span", { class: "sign", role: "button", on: { pointerdown: (event) => startDrag(event, id), keydown: (event) => stepBy(event, id) } });
    const title = el("b");
    const sub = el("small");
    const opener = el("button", { type: "button", class: "name", on: { click: () => queue.open(id) } }, icon("chevron", "chevron"), title, sub);
    const params = el("div", { class: "params", role: "cell" });
    const machine = choice("Computer", (value) => change(id, { machine: value || null }));
    const cores = choice("Cores", (value) => change(id, { cores: Number(value) || null }));
    const priority = choice("Priority", (value) => change(id, { priority: value }));
    const texts = { machine: el("span"), gpu: el("small"), cores: el("span"), memory: el("small"), priority: el("span") };
    const status = el("div");
    const resume = button("Resume", "small", () => send({ action: "pause", jobs: waitingIds(id), paused: false }));
    const progress = el("div", { class: "progress", role: "cell" }, status, resume);
    const act = el("button", { type: "button", class: "act", on: { click: () => actOn(id) } });
    const cells = el("div", {
      class: "cells",
      on: { click: (event) => { if (!event.target.closest("button, select, input, .sign")) queue.open(id); } },
    },
    el("div", { class: "c-tick", role: "cell" }, tick), el("div", { role: "cell" }, sign), el("div", { class: "c-name", role: "cell" }, opener), params,
    el("div", { class: "c-machine", role: "cell" }, machine.node, texts.machine, texts.gpu), el("div", { class: "c-cores", role: "cell" }, cores.node, texts.cores, texts.memory),
    el("div", { class: "c-priority", role: "cell" }, priority.node, texts.priority), progress, el("div", { class: "c-act", role: "cell" }, act));
    const node = el("div", { class: "row", role: "row", "data-id": id, on: { pointerenter: () => queue.light(id), pointerleave: () => queue.light(null) } }, cells);
    let detail = null;

    return {
      node,
      update(entry) {
        const { jobs, active, waiting, state } = entry;
        const isOpen = view.open === id;
        node.className = ["row", hueOf(jobs[0]), state, isOpen ? "opened" : "", lit === id || jobs.some((j) => j.id === lit) ? "lit" : ""].filter(Boolean).join(" ");
        tick.hidden = !waiting.length;
        tick.checked = view.ticked.has(id);
        tick.setAttribute("aria-label", `Tick ${id}`);
        sign.className = `sign ${state}`;
        sign.title = state === "waiting" ? "Drag to another place in the queue, or use the arrow keys" : "";
        sign.tabIndex = state === "waiting" ? 0 : -1;
        sign.setAttribute("aria-label", state === "waiting" ? `Place ${entry.place} in the queue` : state);
        redraw(sign, [state, entry.place], () => (SIGNS[state] ? icon(SIGNS[state]) : String(entry.place)));
        setText(title, entry.name);
        setText(sub, [entry.label || id, entry.project, entry.agent].join(" · "));
        opener.setAttribute("aria-expanded", String(isOpen));
        redraw(params, [entry.file, jobs.map((j) => j.params)], () => paramsOf(entry));

        const at = waiting.length ? waiting : active.length ? active : jobs;
        const level = common(at, (j) => j.priority);
        priority.node.className = texts.priority.className = `hue-${PRIORITY_HUE[level] ?? "rest"}`;
        const fixed = common(waiting, (j) => j.set.machine);
        for (const [field, text] of [[machine, texts.machine], [cores, texts.cores], [priority, texts.priority]]) {
          field.node.hidden = !waiting.length;
          text.hidden = Boolean(waiting.length);
        }
        if (waiting.length) {
          const most = Math.max(...panel.state.machines.map((m) => m.coreLimit));
          machine.update([["", "Any computer"], ...panel.state.machines.map((m) => [m.id, m.name])], fixed || "");
          cores.update(setting(CORES.filter((n) => n <= most).map((n) => [String(n), plural(n, "core")]), common(waiting, (j) => j.set.cores), common(at, (j) => j.cores), ""), String(common(waiting, (j) => j.set.cores) || ""));
          priority.update([...(level === "mixed" ? [["mixed", "Different"]] : []), ...Object.entries(PRIORITY)], level);
        } else {
          const used = [...new Set(at.map((j) => j.machine).filter(Boolean))].map((m) => (machineOf(m) || { name: m }).name);
          setText(texts.machine, entry.machineName || used.join(", ") || "Unassigned");
          setText(texts.cores, at[0].cores ? `${plural(at[0].cores, "core")}${jobs.length > 1 ? " each" : ""}` : "");
          setText(texts.priority, PRIORITY[at[0].priority] || "Unknown");
        }
        setText(texts.gpu, at.some((j) => j.gpu) ? "GPU" : "");
        setText(texts.memory, at[0].memory ? `${at[0].memory} GB${jobs.length > 1 ? " each" : ""}` : "");
        drawProgress(status, entry);
        resume.hidden = state !== "paused";
        resume.title = waiting[0]?.priority === "cutoff" ? "May interrupt lower-priority jobs on " + (machineOf(fixed)?.name || "one eligible computer") : "Allow this job to start";
        resume.setAttribute("aria-label", "Resume " + id);

        const [shape, label] = active.length ? ["stopped", `Stop ${id}`] : waiting.length ? ["remove", `Remove ${id} from the queue`] : ["again", `Run ${id} again`];
        redraw(act, shape, () => icon(shape));
        act.hidden = Boolean(entry.archive) || (active.length > 0 && !active[0].canStop);
        act.title = label;
        act.setAttribute("aria-label", label);

        if (isOpen && !detail && !entry.archive) {
          detail = makeDetail(id);
          node.append(detail.node);
        } else if (!isOpen && detail) {
          detail.node.remove();
          detail = null;
        }
        if (detail) detail.update(entry);
      },
    };
  }

  function actOn(id) {
    const entry = entriesNow().find((e) => e.id === id);
    if (entry.active.length || entry.waiting.length) queue.askStop(entry.jobs.map((j) => j.id));
    else send({ action: "again", jobs: entry.jobs.filter(isEnded).map((j) => j.id) });
  }

  /* The file and its parameters. In a batch the ones that differ come first, from the first to the last value. */
  function paramsOf(entry) {
    const [first] = entry.jobs;
    const chip = (name, value, varies) => el("span", { class: varies ? "param varies" : "param" }, name ? el("i", null, `${name} `) : "", value);
    if (!entry.batch) return [el("code", null, entry.file), ...first.params.map(([name, value]) => chip(name, value))];
    const own = first.own.map(([name], i) => {
      const values = entry.jobs.map((j) => j.own[i][1]);
      return name === "file" ? chip("", rangeText(values, "file"), true) : chip(name, rangeText(values, "value"), true);
    });
    const files = first.own.some(([name]) => name === "file");
    return [files ? "" : el("code", null, entry.file), ...own, ...first.params.filter(([name]) => !first.own.some(([n]) => n === name)).map(([name, value]) => chip(name, value))].filter(Boolean);
  }

  function timeOf(job) {
    if (isActive(job)) return job.state === "stopping" ? ["Stopping", ""] : [span(panel.state.now - job.start) + " elapsed", ""];
    if (isEnded(job)) return [`${WORDS[job.state]} ${moment(job.endedAt)}`, job.start ? `took ${span(job.endedAt - job.start)}` : "did not start"];
    if (job.paused) return ["Paused", ""];
    return ["Waiting", ""];
  }

  /* A part for every run. Where that would be too fine, the runs are put together by state. */
  function stripOf(jobs) {
    const look = (j) => (j.paused ? "paused" : j.state);
    const part = (state, runs) => el("i", { class: state, style: `flex-grow:${runs.length};--share:${runs.reduce((sum, j) => sum + j.percent, 0) / runs.length}%` });
    if (jobs.length <= 60) return jobs.map((j) => part(look(j), [j]));
    return ["done", "failed", "stopped", "stopping", "running", "waiting", "paused"].map((state) => [state, jobs.filter((j) => look(j) === state)]).filter(([, runs]) => runs.length).map(([state, runs]) => part(state, runs));
  }

  function drawProgress(node, entry) {
    const { jobs, waiting } = entry;
    const warning = jobs.map((j) => j.warning || j.error).find(Boolean);
    const reason = waiting.find((job) => !job.paused)?.why;
    if (!entry.batch) {
      const [job] = jobs;
      const [main, more] = reason ? [reason, ""] : timeOf(job);
      redraw(node, [job.state, job.percent, main, more, warning], () => [
        isActive(job) ? el("div", { class: "bar" }, el("i", { style: `width:${job.percent}%` })) : "",
        el("p", null, isActive(job) ? el("b", null, `${job.percent}%`) : "", isActive(job) ? ` ${main}` : main, more ? el("small", null, `, ${more}`) : ""),
        warning ? el("p", { class: job.error ? "bad" : "warn" }, warning) : "",
      ]);
      return;
    }
    const paused = waiting.filter((j) => j.paused).length;
    const text = plural(waiting.length, "run") + (paused ? ", " + paused + " paused" : " waiting");
    redraw(node, [waiting.map((j) => j.paused), text], () => [
      el("div", { class: "strip" }, stripOf(jobs)),
      el("p", null, text),
    ]);
  }

  // ------------------------------------------------------------------ an open entry

  function makeDetail(id) {
    const runs = el("div", { class: "runs" });
    const facts = el("div", { class: "facts" });
    const memory = choice("Memory", (value) => send({ action: "set", jobs: shownJobs().filter(isWaiting).map((j) => j.id), memory: Number(value) || null }));
    const gpu = choice("GPU", (value) => send({ action: "set", jobs: shownJobs().filter(isWaiting).map((j) => j.id), gpu: value || null }));
    const keep = el("input", { type: "checkbox", on: { change: () => send({ action: "keepModel", jobs: shownJobs().filter((j) => !isEnded(j)).map((j) => j.id), keep: keep.checked }) } });
    const fields = el("div", { class: "fields" }, el("label", null, "Memory ", memory.node), el("label", null, "GPU ", gpu.node), el("label", { class: "check" }, keep, "Keep the solved model"));
    const buttons = el("div", { class: "buttons" });
    const shownJobs = () => (view.run ? [jobOf(view.run)] : entriesNow().find((e) => e.id === id).jobs).filter(Boolean);

    return {
      node: el("div", { class: "detail" }, runs, facts, el("div", { class: "foot" }, buttons, fields)),
      update(entry) {
        const run = entry.batch ? entry.jobs.find((j) => j.id === view.run) : entry.jobs[0];
        const jobs = run ? [run] : entry.jobs;
        const waiting = jobs.filter(isWaiting);
        runs.hidden = !entry.batch;
        if (entry.batch) drawRuns(runs, entry);
        facts.hidden = !run;
        if (run) drawFacts(facts, run, entry.batch);

        const solves = jobs.filter((j) => !isEnded(j) && j.keepModel !== null);
        fields.hidden = !waiting.length && !solves.length;
        memory.node.parentElement.hidden = !waiting.length;
        gpu.node.parentElement.hidden = !waiting.some((j) => j.canUseGpu);
        keep.parentElement.hidden = !solves.length;
        keep.checked = solves.length > 0 && solves.every((j) => j.keepModel);
        keep.indeterminate = !keep.checked && solves.some((j) => j.keepModel);
        if (waiting.length) {
          const most = Math.max(...panel.state.machines.map((m) => m.memoryLimit));
          const fixed = common(waiting, (j) => j.set.memory);
          memory.update(setting(MEMORY.filter((n) => n <= most).map((n) => [String(n), `${n} GB`]), fixed, common(waiting, (j) => j.memory), " GB"), String(fixed || ""));
          gpu.update([["", "Auto"], ["on", "Only with it"], ["off", "Without it"]], common(waiting, (j) => j.set.gpu) || "");
        }
        redraw(buttons, [jobs.map((j) => [j.id, j.state, j.paused])], () => buttonsFor(jobs, jobs[0].batch || id));
      },
    };
  }

  function buttonsFor(jobs, folder) {
    const ids = (list) => list.map((j) => j.id);
    const waiting = jobs.filter(isWaiting);
    const active = jobs.filter((j) => j.canStop);
    const paused = waiting.length > 0 && waiting.every((j) => j.paused);
    const what = jobs.length > 1 ? "all" : "";
    return [
      waiting.length && !paused ? button("Start next", "small", () => send({ action: "move", jobs: ids(waiting), first: true })) : "",
      waiting.length ? button(paused ? "Resume" : "Pause", "small", () => send({ action: "pause", jobs: ids(waiting), paused: !paused })) : "",
      active.length ? button(`Stop ${what}…`.replace(" …", "…"), "small danger", () => queue.askStop(ids(jobs))) : waiting.length ? button(`Remove ${what}`.trim(), "small", () => queue.askStop(ids(jobs))) : "",
      jobs.every(isEnded) ? button("Run again", "small", () => send({ action: "again", jobs: ids(jobs) })) : "",
      button("Show files", "small", () => panel.show("files", { folder })),
    ];
  }

  /* The runs of a batch as tiles. Two parameters make a table with one of them on each side. */
  function drawRuns(node, entry) {
    const { jobs } = entry;
    const names = jobs[0].own.map(([name]) => name);
    const values = names.map((_, i) => [...new Set(jobs.map((j) => j.own[i][1]))]);
    const crossed = names.length === 2 && values[0].length * values[1].length === jobs.length;
    const layout = [crossed, names, values];
    if (node.layout !== JSON.stringify(layout)) {
      node.layout = JSON.stringify(layout);
      node.className = crossed ? "runs crossed" : "runs";
      node.style.setProperty("--columns", crossed ? values[1].length : "");
      const tiles = jobs.map((job) => makeTile(job, crossed));
      node.tiles = tiles;
      node.replaceChildren(...(crossed ? [el("span", { class: "corner" }, `${names[0]} \\ ${names[1]}`), ...values[1].map((v) => el("span", { class: "head" }, v)),
        ...values[0].flatMap((v, i) => [el("span", { class: "side" }, v), ...tiles.slice(i * values[1].length, (i + 1) * values[1].length).map((t) => t.node)])] : tiles.map((t) => t.node)));
    }
    node.tiles.forEach((tile, i) => tile.update(jobs[i]));
  }

  function makeTile({ id, own }, crossed) {
    const text = el("span");
    const node = el("button", {
      type: "button",
      on: { click: () => { view.run = view.run === id ? null : id; panel.draw(); }, pointerenter: (e) => { e.stopPropagation(); queue.light(id); }, pointerleave: () => queue.light(null) },
    }, crossed ? "" : el("b", null, own.map(([, value]) => value).join(", ")), text);
    return {
      node,
      update(job) {
        const state = job.paused ? "paused" : job.state;
        node.className = ["tile", hueOf(job), state, job.warning ? "warned" : "", view.run === id ? "picked" : "", lit === id ? "lit" : ""].filter(Boolean).join(" ");
        node.style.setProperty("--share", `${isActive(job) ? job.percent : 0}%`);
        node.setAttribute("aria-pressed", String(view.run === id));
        node.setAttribute("aria-label", `${id}, ${namesOf(job)[0]}, ${state}`);
        setText(text, isActive(job) ? `${job.percent}%` : isWaiting(job) ? (job.paused ? "paused" : "waiting") : job.state === "done" ? span(job.endedAt - job.start) : job.state);
      },
    };
  }

  function drawFacts(node, job, inBatch) {
    const { step, inUse } = job;
    const ran = job.start && !isWaiting(job);
    const rows = [
      ["File", job.file],
      ran ? ["Computer", listed([machineOf(job.machine)?.name || job.machine, plural(job.cores, "core"), job.gpu ? "GPU" : ""])]
        : ["Target computer", machineOf(job.set.machine)?.name || "Any computer"],
      ["Priority", PRIORITY[job.priority]],
      ...(ran ? [["Started", moment(job.start)], ["Progress", job.stage || step.word + " " + step.done + " of " + step.total]] : []),
      inUse ? ["Memory", `${gb(inUse.memory)} in use, ${job.memory} GB booked`] : ["Memory", job.memory ? `${job.memory} GB booked` : "unknown"],
      ...(job.state === "done" && job.keepModel !== null ? [["Solved model", job.keepModel ? "kept" : "not kept"]] : []),
      job.toldAt ? ["Agent", `${job.agent} told ${moment(job.toldAt)}`] : ["Agent", `${job.agent} is told ${inBatch ? "when all runs have ended" : "at the end"}`],
    ];
    const note = isWaiting(job) && job.priority === "cutoff" ? "Cutoff may interrupt lower-priority jobs on " + (machineOf(job.set.machine)?.name || "one eligible computer") + ". Interrupted jobs restart from scratch."
      : job.error || job.warning || job.why;
    redraw(node, [rows, job.params, note, job.log], () => [
      el("section", null, el("h4", null, inBatch ? `Parameters of ${job.id}` : "Parameters"), el("dl", { class: "values" }, job.params.flatMap(([name, value]) => [el("dt", null, name), el("dd", null, value)]))),
      el("section", null, el("h4", null, "Run"), el("dl", null, rows.flatMap(([name, value]) => [el("dt", null, name), el("dd", null, value)])), note ? el("p", { class: job.error ? "bad" : job.warning ? "warn" : "why" }, note) : ""),
      el("section", null, el("h4", null, "Log"), job.log.length ? el("pre", null, job.log.join("\n")) : el("p", { class: "why" }, "Nothing yet.")),
    ]);
  }

  // ------------------------------------------------------------------ several at once

  const bulk = {
    priority: choice("Priority of the ticked jobs", (value) => bulkSet({ priority: value })),
    machine: choice("Computer of the ticked jobs", (value) => bulkSet({ machine: value === "auto" ? null : value })),
    cores: choice("Cores of the ticked jobs", (value) => bulkSet({ cores: value === "auto" ? null : Number(value) })),
  };
  const tickedJobs = () => entriesNow().filter((e) => view.ticked.has(e.id)).flatMap((e) => e.waiting);
  const bulkIds = (test) => tickedJobs().filter(test).map((j) => j.id);

  function bulkSet(settings) {
    for (const field of Object.values(bulk)) field.node.value = "";
    send(Object.assign({ action: "set", jobs: bulkIds(isWaiting) }, settings));
  }

  const bulkText = el("b");
  $("bulk").append(
    bulkText, bulk.priority.node, bulk.machine.node, bulk.cores.node,
    button("Pause", "small", () => send({ action: "pause", jobs: bulkIds(isWaiting), paused: true })),
    button("Resume", "small", () => send({ action: "pause", jobs: bulkIds(isWaiting), paused: false })),
    button("Stop…", "small danger", () => queue.askStop(bulkIds(() => true))),
    button("Untick all", "small plain", () => { view.ticked.clear(); panel.draw(); }));

  function drawBulk(open) {
    const some = view.ticked.size > 0;
    $("bulk").hidden = !some;
    $("tools").hidden = some || !panel.state.jobs.length;
    $("tick-all").checked = open.length > 0 && open.every((e) => view.ticked.has(e.id));
    $("tick-all").indeterminate = some && !$("tick-all").checked;
    $("tick-all").disabled = !open.length;
    if (!some) return;
    const jobs = tickedJobs();
    setText(bulkText, `${view.ticked.size} ticked${jobs.length > view.ticked.size ? `, ${plural(jobs.length, "run")}` : ""}`);
    const most = Math.max(...panel.state.machines.map((m) => m.coreLimit));
    bulk.priority.update([["", "Priority"], ...Object.entries(PRIORITY)], "");
    bulk.machine.update([["", "Computer"], ["auto", "Any computer"], ...panel.state.machines.map((m) => [m.id, m.name])], "");
    bulk.cores.update([["", "Cores"], ["auto", "Auto"], ...CORES.filter((n) => n <= most).map((n) => [String(n), plural(n, "core")])], "");
  }

  $("tick-all").addEventListener("change", (e) => {
    view.ticked = new Set(e.target.checked ? entriesNow().filter((entry) => matches(entry) && entry.waiting.length).map((entry) => entry.id) : []);
    panel.draw();
  });

  // ------------------------------------------------------------------ dragging a row

  /* The rows that can change places, from top to bottom. */
  function movable() {
    const entries = new Map(entriesNow().map((entry) => [entry.id, entry]));
    return [...$("rows").children].map((node) => ({ node, entry: entries.get(node.dataset.id) })).filter(({ entry }) => entry?.waiting.length);
  }

  /* The number of a waiting entry is its handle. A batch moves with all runs that still wait. */
  function startDrag(event, id) {
    const mine = entriesNow().find((e) => e.id === id);
    if (event.button !== 0 || !mine || !mine.waiting.length || mine.active.length) return;
    const line = $("drop-line");
    queue.drag(event, {
      title: mine.name,
      jobs: mine.waiting.map((j) => j.id),
      aim(e) {
        if (!document.elementFromPoint(e.clientX, e.clientY)?.closest("#rows")) { line.hidden = true; return null; }
        const others = movable().filter(({ entry }) => entry.id !== id);
        if (!others.length) return null;
        const boxes = others.map(({ node, entry }) => ({ entry, box: node.getBoundingClientRect() }));
        const next = boxes.find(({ box }) => e.clientY < box.top + box.height / 2);
        const spot = next || boxes[boxes.length - 1];
        line.hidden = false;
        line.style.cssText = `left:${spot.box.left}px;width:${spot.box.width}px;top:${next ? spot.box.top - 1 : spot.box.bottom - 1}px`;
        const { waiting } = spot.entry;
        return { command: Object.assign({ action: "move", jobs: mine.waiting.map((j) => j.id) }, next ? { before: waiting[0].id } : { after: waiting[waiting.length - 1].id }) };
      },
      end: () => { line.hidden = true; },
    });
  }

  /* One place earlier or later with the arrow keys. */
  async function stepBy(event, id) {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    const queue = movable().map(({ entry }) => entry);
    const at = queue.findIndex((e) => e.id === id);
    const next = step && at >= 0 && queue[at + step];
    if (!next) return;
    event.preventDefault();
    const sign = event.currentTarget;
    await send(Object.assign({ action: "move", jobs: queue[at].waiting.map((j) => j.id) }, step < 0 ? { before: next.waiting[0].id } : { after: next.waiting[next.waiting.length - 1].id }));
    sign.focus(); // the row has moved, which takes the focus away
  }

  // ------------------------------------------------------------------ open and highlight

  Object.assign(queue, {
    drawList,
    /* A job, a batch, or one run of a batch. The same one again closes it. */
    open(id) {
      const job = jobOf(id);
      const entry = entriesNow().find((e) => e.jobs.some((j) => j.id === id))?.id || id;
      const run = entry !== id ? id : null;
      const same = view.open === entry && view.run === run;
      view.open = same ? null : entry;
      view.run = same ? null : run;
      panel.draw();
      const parent = job && isActive(job) ? "selection" : job && isEnded(job) ? "ended" : "rows";
      const row = $(parent).entries.get(entry)?.node;
      const tile = row && row.querySelector(".tile.picked");
      if (tile) tile.parentElement.scrollTop = tile.offsetTop - tile.parentElement.offsetTop - 60;
      if (row && !same) row.scrollIntoView({ block: row.offsetHeight > $("list").clientHeight - 40 ? "start" : "nearest", behavior: "smooth" });
    },
    light(id) {
      if (lit === id || queue.moving.length) return;
      lit = id;
      panel.draw();
    },
    isLit: (job) => lit !== null && (job.id === lit || job.batch === lit),
  });
})();
