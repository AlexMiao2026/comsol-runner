/* The list below the schedule: every job and batch with its parameters, where and how it runs, and how
 * far it is. What still waits can be changed in place. An open entry shows its runs, facts and log. */
(function () {
  "use strict";

  const { $, el, icon, button, setText, redraw, keyed, choice, CORES, PRIORITY, view, isActive, isWaiting, isEnded, machineOf, queueOrder, batchOf, hueOf, plural, gb, listed, clock, moment, span, rangeText, namesOf, send } = panel;
  const ENDED_FIRST = 6;
  const MEMORY = [4, 8, 16, 24, 32, 48, 64, 96, 128, 192, 256];
  const SIGNS = { running: "running", done: "done", failed: "failed", stopped: "stopped", paused: "paused" };
  const WORDS = { done: "Done", failed: "Failed", stopped: "Stopped" };
  let lit = null; // id of the job, run or batch under the pointer

  // ------------------------------------------------------------------ entries

  /* One entry for everything that was handed in together. */
  function entriesNow() {
    const groups = new Map();
    for (const job of panel.state.jobs) {
      const id = job.batch || job.id;
      groups.set(id, [...(groups.get(id) || []), job]);
    }
    return [...groups].map(([id, jobs]) => {
      const active = jobs.filter(isActive);
      const waiting = jobs.filter(isWaiting).sort(queueOrder);
      const state = active.length ? "running" : waiting.length ? (waiting.every((j) => j.paused) ? "paused" : "waiting")
        : ["failed", "stopped"].find((ended) => jobs.some((j) => j.state === ended)) || "done";
      const { project, agent, file, batch, name } = jobs[0];
      return { id, jobs, active, waiting, state, project, agent, file, batch: Boolean(batch), name: batch ? batchOf(id).name : name, endedAt: Math.max(...jobs.map((j) => j.endedAt || 0)) };
    });
  }

  function matches(entry) {
    if (view.project && entry.project !== view.project) return false;
    if (view.state && !entry.jobs.some((j) => (view.state === "running" ? isActive(j) : j.state === view.state))) return false;
    if (!view.text) return true;
    const words = [entry.id, entry.name, entry.project, entry.agent, ...entry.jobs.flatMap((j) => [j.id, j.file, ...j.params.flat()])].join(" ").toLowerCase();
    return view.text.split(/\s+/).every((word) => words.includes(word));
  }

  function drawList() {
    const all = entriesNow();
    const shown = all.filter(matches);
    const open = shown.filter((e) => e.active.length || e.waiting.length).sort((a, b) => (a.active.length && b.active.length ? a.active[0].start - b.active[0].start
      : a.active.length ? -1 : b.active.length ? 1 : queueOrder(a.waiting[0], b.waiting[0])));
    const ended = shown.filter((e) => !open.includes(e)).sort((a, b) => b.endedAt - a.endedAt);
    let place = 0;
    open.filter((e) => !e.active.length).forEach((e) => { e.place = ++place; });

    const some = view.allEnded || view.state || view.text ? ended : ended.filter((e, i) => i < ENDED_FIRST || e.id === view.open);
    for (const id of view.ticked) if (!all.some((e) => e.id === id && (e.active.length || e.waiting.length))) view.ticked.delete(id);
    keyed($("rows"), [...open, ...some], (e) => e.id, makeRow);
    $("more-ended").hidden = ended.length <= some.length;
    setText($("more-ended"), `Show ${ended.length - some.length} more that ended`);
    const none = !open.length && !ended.length;
    $("no-jobs").hidden = !none;
    if (none) redraw($("no-jobs"), all.length, () => (all.length ? "Nothing matches." : ["Nothing to run yet. An agent hands in work with ", el("code", null, "comsolq submit RingSweep.java gap=0.4[mm]")]));
    drawBulk(open);
  }

  // ------------------------------------------------------------------ one row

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
    const opener = el("button", { type: "button", class: "name", on: { click: () => panel.open(id) } }, icon("chevron", "chevron"), title, sub);
    const params = el("div", { class: "params", role: "cell" });
    const machine = choice("Computer", (value) => change(id, { machine: value || null }));
    const cores = choice("Cores", (value) => change(id, { cores: Number(value) || null }));
    const priority = choice("Priority", (value) => change(id, { priority: value }));
    const texts = { machine: el("span"), gpu: el("small"), cores: el("span"), memory: el("small"), priority: el("span") };
    const progress = el("div", { class: "progress", role: "cell" });
    const act = el("button", { type: "button", class: "act", on: { click: () => actOn(id) } });
    const cells = el("div", {
      class: "cells",
      on: { click: (event) => { if (!event.target.closest("button, select, input, .sign")) panel.open(id); } },
    },
    el("div", { class: "c-tick", role: "cell" }, tick), el("div", { role: "cell" }, sign), el("div", { class: "c-name", role: "cell" }, opener), params,
    el("div", { class: "c-machine", role: "cell" }, machine.node, texts.machine, texts.gpu), el("div", { class: "c-cores", role: "cell" }, cores.node, texts.cores, texts.memory),
    el("div", { class: "c-priority", role: "cell" }, priority.node, texts.priority), progress, el("div", { class: "c-act", role: "cell" }, act));
    const node = el("div", { class: "row", role: "row", "data-id": id, on: { pointerenter: () => panel.light(id), pointerleave: () => panel.light(null) } }, cells);
    let detail = null;

    return {
      node,
      update(entry) {
        const { jobs, active, waiting, state } = entry;
        const isOpen = view.open === id;
        const live = active.length || waiting.length;
        node.className = ["row", hueOf(entry.project), state, isOpen ? "opened" : "", lit === id || jobs.some((j) => j.id === lit) ? "lit" : ""].filter(Boolean).join(" ");
        tick.disabled = !live;
        tick.checked = view.ticked.has(id);
        tick.setAttribute("aria-label", `Tick ${id}`);
        sign.className = `sign ${state}`;
        sign.title = state === "waiting" ? "Drag to another place in the queue, or use the arrow keys" : "";
        sign.tabIndex = state === "waiting" ? 0 : -1;
        sign.setAttribute("aria-label", state === "waiting" ? `Place ${entry.place} in the queue` : state);
        redraw(sign, [state, entry.place], () => (SIGNS[state] ? icon(SIGNS[state]) : String(entry.place)));
        setText(title, entry.name);
        setText(sub, [id, entry.project, entry.agent].join(" · "));
        opener.setAttribute("aria-expanded", String(isOpen));
        redraw(params, [entry.file, jobs.map((j) => j.params)], () => paramsOf(entry));

        const at = waiting.length ? waiting : active.length ? active : jobs;
        const fixed = common(waiting, (j) => j.set.machine);
        const planned = common(at, (j) => j.machine);
        for (const [field, text] of [[machine, texts.machine], [cores, texts.cores], [priority, texts.priority]]) {
          field.node.hidden = !waiting.length;
          text.hidden = Boolean(waiting.length);
        }
        if (waiting.length) {
          const most = Math.max(...panel.state.machines.map((m) => m.coreLimit));
          machine.update(setting(panel.state.machines.map((m) => [m.id, m.name]), fixed, planned && planned !== "mixed" ? machineOf(planned).name : planned, ""), fixed || "");
          cores.update(setting(CORES.filter((n) => n <= most).map((n) => [String(n), plural(n, "core")]), common(waiting, (j) => j.set.cores), common(at, (j) => j.cores), ""), String(common(waiting, (j) => j.set.cores) || ""));
          const level = common(waiting, (j) => j.priority);
          priority.update([...(level === "mixed" ? [["mixed", "Different"]] : []), ...Object.entries(PRIORITY)], level);
        } else {
          const used = [...new Set(at.map((j) => j.machine).filter(Boolean))].map((m) => (machineOf(m) || { name: m }).name);
          setText(texts.machine, used.join(", "));
          setText(texts.cores, at[0].cores ? `${plural(at[0].cores, "core")}${jobs.length > 1 ? " each" : ""}` : "");
          setText(texts.priority, live ? PRIORITY[at[0].priority] : "");
        }
        setText(texts.gpu, at.some((j) => j.gpu) ? "GPU" : "");
        setText(texts.memory, at[0].memory ? `${at[0].memory} GB${jobs.length > 1 ? " each" : ""}` : "");
        drawProgress(progress, entry);

        const [shape, label] = active.length ? ["stopped", `Stop ${id}`] : waiting.length ? ["remove", `Remove ${id} from the queue`] : ["again", `Run ${id} again`];
        redraw(act, shape, () => icon(shape));
        act.title = label;
        act.setAttribute("aria-label", label);

        if (isOpen && !detail) {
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
    if (entry.active.length || entry.waiting.length) panel.askStop(entry.jobs.map((j) => j.id));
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
    if (isActive(job)) return job.state === "stopping" ? ["Stopping", ""] : [`${span(job.end - panel.state.now)} left`, `ends ${clock(job.end)}`];
    if (isEnded(job)) return [`${WORDS[job.state]} ${moment(job.endedAt)}`, job.start ? `took ${span(job.endedAt - job.start)}` : "did not start"];
    if (job.paused) return ["Paused", ""];
    return job.start ? [`Starts ${clock(job.start)}`, `takes ${span(job.end - job.start)}`] : ["Cannot start", ""];
  }

  /* A part for every run. Where that would be too fine, the runs are put together by state. */
  function stripOf(jobs) {
    const look = (j) => (j.paused ? "paused" : j.state);
    const part = (state, runs) => el("i", { class: state, style: `flex-grow:${runs.length};--share:${runs.reduce((sum, j) => sum + j.percent, 0) / runs.length}%` });
    if (jobs.length <= 60) return jobs.map((j) => part(look(j), [j]));
    return ["done", "failed", "stopped", "stopping", "running", "waiting", "paused"].map((state) => [state, jobs.filter((j) => look(j) === state)]).filter(([, runs]) => runs.length).map(([state, runs]) => part(state, runs));
  }

  function drawProgress(node, entry) {
    const { jobs, active, waiting } = entry;
    const warning = jobs.map((j) => j.warning || (isWaiting(j) && !j.start && !j.paused ? j.why : "")).find(Boolean) || (entry.state === "failed" ? jobs.find((j) => j.error).error : "");
    if (!entry.batch) {
      const [job] = jobs;
      const [main, more] = timeOf(job);
      redraw(node, [job.state, job.percent, main, more, warning], () => [
        isActive(job) ? el("div", { class: "bar" }, el("i", { style: `width:${job.percent}%` })) : "",
        el("p", null, isActive(job) ? el("b", null, `${job.percent}%`) : "", isActive(job) ? ` ${main}` : main, more ? el("small", null, `, ${more}`) : ""),
        warning ? el("p", { class: job.error ? "bad" : "warn" }, warning) : "",
      ]);
      return;
    }
    const [done, failed, stopped] = ["done", "failed", "stopped"].map((state) => jobs.filter((j) => j.state === state).length);
    const last = Math.max(...jobs.map((j) => j.end || 0));
    const all = waiting.every((j) => j.start || j.paused);
    const text = listed([`${done} of ${jobs.length} done`, active.length ? `${active.length} running` : "", failed ? `${failed} failed` : "", stopped ? `${stopped} stopped` : ""]);
    const more = active.length || waiting.length ? (all && last ? `ends ${clock(last)}` : "") : moment(entry.endedAt);
    redraw(node, [jobs.map((j) => [j.state, j.paused, isActive(j) ? j.percent : 0]), text, more, warning], () => [
      el("div", { class: "strip" }, stripOf(jobs)),
      el("p", null, text, more ? el("small", null, `, ${more}`) : ""),
      warning ? el("p", { class: failed && warning !== jobs.map((j) => j.warning).find(Boolean) ? "bad" : "warn" }, warning) : "",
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
    const shownJobs = () => (view.run ? [panel.jobs.get(view.run)] : entriesNow().find((e) => e.id === id).jobs).filter(Boolean);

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
        redraw(buttons, [jobs.map((j) => [j.id, j.state, j.paused])], () => buttonsFor(jobs, id));
      },
    };
  }

  function buttonsFor(jobs, folder) {
    const ids = (list) => list.map((j) => j.id);
    const waiting = jobs.filter(isWaiting);
    const active = jobs.filter((j) => j.state === "running");
    const paused = waiting.length > 0 && waiting.every((j) => j.paused);
    const what = jobs.length > 1 ? "all" : "";
    return [
      waiting.length && !paused ? button("Start next", "small", () => send({ action: "move", jobs: ids(waiting), first: true })) : "",
      waiting.length ? button(paused ? "Resume" : "Pause", "small", () => send({ action: "pause", jobs: ids(waiting), paused: !paused })) : "",
      active.length ? button(`Stop ${what}…`.replace(" …", "…"), "small danger", () => panel.askStop(ids(jobs))) : waiting.length ? button(`Remove ${what}`.trim(), "small", () => panel.askStop(ids(jobs))) : "",
      !active.length && !waiting.length ? button("Run again", "small", () => send({ action: "again", jobs: ids(jobs) })) : "",
      button("Show files", "small", () => panel.showFolder(folder)),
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
      on: { click: () => { view.run = view.run === id ? null : id; panel.draw(); }, pointerenter: (e) => { e.stopPropagation(); panel.light(id); }, pointerleave: () => panel.light(null) },
    }, crossed ? "" : el("b", null, own.map(([, value]) => value).join(", ")), text);
    return {
      node,
      update(job) {
        const state = job.paused ? "paused" : job.state;
        node.className = ["tile", state, job.warning ? "warned" : "", view.run === id ? "picked" : "", lit === id ? "lit" : ""].filter(Boolean).join(" ");
        node.style.setProperty("--share", `${isActive(job) ? job.percent : 0}%`);
        node.setAttribute("aria-pressed", String(view.run === id));
        node.setAttribute("aria-label", `${id}, ${namesOf(job)[0]}, ${state}`);
        setText(text, isActive(job) ? `${job.percent}%` : isWaiting(job) ? (job.paused ? "paused" : job.start ? clock(job.start) : "cannot start") : job.state === "done" ? span(job.endedAt - job.start) : job.state);
      },
    };
  }

  function drawFacts(node, job, inBatch) {
    const { step, inUse } = job;
    const ran = job.start && !isWaiting(job);
    const rows = [
      ["File", job.file],
      ["Computer", job.machine ? listed([(machineOf(job.machine) || { name: job.machine }).name, plural(job.cores, "core"), job.gpu ? "GPU" : ""]) : "none"],
      ran ? ["Started", moment(job.start)] : ["Starts", job.start ? clock(job.start) : "no time yet"],
      ran ? ["Progress", job.stage || `${step.word} ${isActive(job) ? Math.min(step.done + 1, step.total) : step.done} of ${step.total}`] : ["Takes", job.start ? span(job.end - job.start) : "unknown"],
      inUse ? ["Memory", `${gb(inUse.memory)} in use, ${job.memory} GB booked`] : ["Memory", job.memory ? `${job.memory} GB booked` : "unknown"],
      ...(job.state === "done" && job.keepModel !== null ? [["Solved model", job.keepModel ? "kept" : "not kept"]] : []),
      job.toldAt ? ["Agent", `${job.agent} told ${moment(job.toldAt)}`] : ["Agent", `${job.agent} is told ${inBatch ? "when all runs have ended" : "at the end"}`],
    ];
    const note = job.error || job.warning || job.why;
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
  const tickedJobs = () => entriesNow().filter((e) => view.ticked.has(e.id)).flatMap((e) => [...e.active, ...e.waiting]);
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
    button("Stop…", "small danger", () => panel.askStop(bulkIds(() => true))),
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
    bulk.machine.update([["", "Computer"], ["auto", "Auto"], ...panel.state.machines.map((m) => [m.id, m.name])], "");
    bulk.cores.update([["", "Cores"], ["auto", "Auto"], ...CORES.filter((n) => n <= most).map((n) => [String(n), plural(n, "core")])], "");
  }

  $("tick-all").addEventListener("change", (e) => {
    view.ticked = new Set(e.target.checked ? entriesNow().filter((entry) => matches(entry) && (entry.active.length || entry.waiting.length)).map((entry) => entry.id) : []);
    panel.draw();
  });

  // ------------------------------------------------------------------ dragging a row

  /* The rows that can change places, from top to bottom. */
  const movable = () => [...$("rows").children].map((node) => ({ node, entry: entriesNow().find((e) => e.id === node.dataset.id) })).filter(({ entry }) => entry && entry.waiting.length && !entry.active.length);

  /* The number of a waiting entry is its handle. A batch moves with all runs that still wait. */
  function startDrag(event, id) {
    const mine = entriesNow().find((e) => e.id === id);
    if (event.button !== 0 || !mine || !mine.waiting.length || mine.active.length) return;
    const line = $("drop-line");
    panel.drag(event, {
      title: mine.name,
      jobs: mine.waiting.map((j) => j.id),
      aim(e) {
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

  Object.assign(panel, {
    drawList,
    /* A job, a batch, or one run of a batch. The same one again closes it. */
    open(id) {
      const job = panel.jobs.get(id);
      const entry = job && job.batch ? job.batch : id;
      const run = job && job.batch ? id : null;
      const same = view.open === entry && view.run === run;
      view.open = same ? null : entry;
      view.run = same ? null : run;
      panel.draw();
      const row = $("rows").querySelector(`[data-id="${entry}"]`);
      const tile = row && row.querySelector(".tile.picked");
      if (tile) tile.parentElement.scrollTop = tile.offsetTop - tile.parentElement.offsetTop - 60;
      if (row && !same) row.scrollIntoView({ block: row.offsetHeight > $("list").clientHeight - 40 ? "start" : "nearest", behavior: "smooth" });
    },
    light(id) {
      if (lit === id || panel.moving.length) return;
      lit = id;
      panel.draw();
    },
    isLit: (job) => lit !== null && (job.id === lit || job.batch === lit),
  });
})();
