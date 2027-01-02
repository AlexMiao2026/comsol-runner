/* Batch runs, parameters, controls and the log for the selected job. */
(function () {
  "use strict";

  const { el, button, setText, redraw, isActive, isWaiting, isEnded, machineOf, plural, gb, listed, moment,
    send, hueOf, PRIORITY, span } = panel;
  const jobsPage = panel.page("jobs");
  const view = jobsPage.selection;

  /* "0.4, 0.6, 0.8 mm" or "0.40 … 1.55 mm · 24 values" for one parameter in several runs. */
  function rangeText(values, word) {
    const all = [...new Set(values)];
    const unit = all[0].slice(all[0].indexOf(" "));
    const short = all[0].includes(" ") && all.every((v) => v.endsWith(unit)) ? all.map((v, i) => (i < all.length - 1 ? v.slice(0, -unit.length) : v)) : all;
    return all.length < 4 ? short.join(", ") : `${short[0]} … ${short[short.length - 1]} · ${plural(all.length, word)}`;
  }

  /* The file and its parameters. In a batch the ones that differ come first, from the first to the last value. */
  function paramsOf(entry) {
    const [first] = entry.jobs;
    const chip = (name, value, varies) => el("span", { class: varies ? "param varies" : "param" }, name ? el("i", null, `${name} `) : "", value);
    const own = first.own.map(([name], i) => {
      const values = entry.jobs.map((j) => j.own[i][1]);
      return name === "file" ? chip("", rangeText(values, "file"), true) : chip(name, rangeText(values, "value"), true);
    });
    const files = first.own.some(([name]) => name === "file");
    return [files ? "" : el("code", null, entry.file), ...own, ...first.params.filter(([name]) => !first.own.some(([n]) => n === name)).map(([name, value]) => chip(name, value))].filter(Boolean);
  }

  function makeDetail(id) {
    const params = el("div", { class: "params" });
    const runs = el("div", { class: "runs" });
    const facts = el("div", { class: "facts" });
    const fields = panel.makeFields();
    const keep = el("input", { type: "checkbox" });
    const showKeep = panel.bindEdit(keep, () => ({ keepModel: keep.checked }));
    const controls = el("div", { class: "fields" },
      Object.values(fields).map((f) => el("label", null, f.node.getAttribute("aria-label"), f.wrapper || f.node)),
      el("label", { class: "check" }, keep, "Keep the solved model"));
    const buttons = el("div", { class: "buttons" });

    return {
      node: el("div", { class: "detail" }, params, runs, el("div", { class: "foot" }, buttons, controls), facts),
      update(entry) {
        const run = entry.batch ? entry.jobs.find((j) => j.id === view.run) : entry.jobs[0];
        params.hidden = !entry.batch;
        if (entry.batch) redraw(params, entry.jobs.map((j) => [j.file, j.params]), () => paramsOf(entry));
        const jobs = run ? [run] : entry.jobs;
        const waiting = jobs.filter(isWaiting);
        runs.hidden = !entry.batch;
        if (entry.batch) drawRuns(runs, entry);
        facts.hidden = !run;
        if (run) drawFacts(facts, run, entry.batch);

        buttons.hidden = Boolean(entry.archive);
        if (entry.archive) { controls.hidden = true; return; }
        const solves = jobs.filter((j) => !isEnded(j) && j.keepModel !== null);
        controls.hidden = !waiting.length && !solves.length;
        for (const [key, field] of Object.entries(fields)) {
          (field.wrapper || field.node).parentElement.hidden = !waiting.length || (key === "gpu" && !waiting.some((j) => j.canUseGpu));
        }
        if (waiting.length) panel.updateFields(fields, waiting);
        keep.parentElement.hidden = !solves.length;
        if (showKeep(solves)) {
          keep.checked = solves.length > 0 && solves.every((j) => j.keepModel);
          keep.indeterminate = !keep.checked && solves.some((j) => j.keepModel);
        }
        redraw(buttons, [jobs.map((j) => [j.id, j.state, j.paused, j.canStop])], () => buttonsFor(jobs, jobs[0].batch || id));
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
      active.length ? button(`Stop ${what}…`.replace(" …", "…"), "small danger", () => panel.askStop(ids(jobs))) : waiting.length ? button(`Remove ${what}`.trim(), "small", () => panel.askStop(ids(jobs))) : "",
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
    const layout = [crossed, names, values, jobs.map((j) => j.id)];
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
    if (node.selected !== view.run) {
      node.selected = view.run;
      node.querySelector(".picked")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }

  function makeTile({ id, own }, crossed) {
    const text = el("span");
    const node = el("button", {
      type: "button",
      on: { click: () => { view.run = view.run === id ? null : id; panel.draw(); } },
    }, crossed ? "" : el("b", null, own.map(([, value]) => value).join(", ")), text);
    return {
      node,
      update(job) {
        const state = job.paused ? "paused" : job.state;
        node.className = ["tile", hueOf(job), state, job.warning ? "warned" : "", view.run === id ? "picked" : ""].filter(Boolean).join(" ");
        node.style.setProperty("--share", `${isActive(job) ? job.percent : 0}%`);
        node.setAttribute("aria-pressed", String(view.run === id));
        node.setAttribute("aria-label", `${id}, ${job.name}, ${state}`);
        setText(text, isActive(job) ? `${job.percent}%` : isWaiting(job) ? (job.paused ? "paused" : "waiting") : job.state === "done" ? span(job.endedAt - job.start) : job.state);
      },
    };
  }

  function waitDetail({ machine, gpu, reason, required, available, limit, blockingJob, state }) {
    const name = machineOf(machine)?.name || machine;
    const option = name + (gpu ? " · GPU" : " · CPU");
    switch (reason) {
      case "coreLimit": return `${option} needs ${plural(required, "core")}. Limit ${limit}, ${available} available.`;
      case "memoryLimit": return `${option} needs ${required} GB of memory. Limit ${limit} GB, ${available} GB available.`;
      case "cores": return `${option} needs ${plural(required, "core")}. ${available} available.`;
      case "memory": return `${option} needs ${gb(required)} of memory. ${gb(available)} available.`;
      case "gpuBusy": return blockingJob ? `${option} is in use by ${blockingJob}.` : `${option} is in use.`;
      case "gpuDisabled": return `${option} use is turned off.`;
      case "gpuUnavailable": return `${name} · No suitable GPU.`;
      case "disk": return `${option} needs ${gb(required)} of free disk space. ${gb(available)} available.`;
      case "offline": return `${name} · Offline. Capacity unknown.`;
      case "paused": return `${option} takes no new jobs.`;
      case "helper": return `${option} · ${state === "draining" ? "Finishing current jobs before stopping the helper" : "Helper stopped"}`;
    }
  }

  function drawFacts(node, job, inBatch) {
    if (job.archive) {
      const { machine, cores, memory, gpu } = panel.resources(job);
      redraw(node, job, () => el("section", null, el("h4", null, "Run history"),
        el("p", null, [job.label, machine, cores, memory, "GPU " + gpu, panel.times(job).hint].join(" · "))));
      return;
    }
    const { step, inUse } = job;
    const ran = job.start != null && !isWaiting(job);
    const rows = [
      ["File", job.file],
      ["Project", job.project],
      ...(job.python ? [["Environment", job.python.environment], ["Requires", job.python.requires.join(", ")],
        ["Inputs", job.python.inputs.join(", ")], ["Outputs", job.python.outputs.join(", ")]].filter(([, value]) => value) : []),
      ran ? ["Computer", listed([machineOf(job.machine)?.name || job.machine, plural(job.cores, "core"), job.gpu ? "GPU" : ""])]
        : ["Target computer", machineOf(job.set.machine)?.name || "Any computer"],
      ["Priority", PRIORITY[job.priority]],
      ["Retry", (job.retries ?? 1) ? (job.retriesUsed ?? 0) + "/" + (job.retries ?? 1) : "Off"],
      ...(ran ? [["Started", moment(job.start)], ["Progress", job.stage || step.word + " " + step.done + " of " + step.total]] : []),
      ["RAM requested", job.set.memory ? gb(job.set.memory) : "Auto"],
      ...(ran ? [
        ["RAM at start", job.initialMemory ? gb(job.initialMemory) : "Unavailable"],
        ["RAM booked", job.memory ? gb(job.memory) : "Unavailable"],
        ["Live RAM", inUse ? gb(inUse.memory) : "Unavailable"],
        ["Live Commit", Number.isFinite(inUse?.commit) ? gb(inUse.commit) : "Unavailable"],
        ["Peak RAM", Number.isFinite(job.peakRam) ? gb(job.peakRam) : "Unavailable"],
        ["Peak Commit", Number.isFinite(job.peakCommit) ? gb(job.peakCommit) : "Unavailable"],
      ] : []),
      ...(job.state === "done" && job.keepModel !== null ? [["Solved model", job.keepModel ? "kept" : "not kept"]] : []),
      job.toldAt ? ["Agent", `${job.agent} told ${moment(job.toldAt)}`] : ["Agent", `${job.agent} is told ${inBatch ? "when all runs have ended" : "at the end"}`],
    ];
    const history = [];
    if (ran) history.push(["Started on " + (machineOf(job.machine)?.name || job.machine), job.start]);
    if (isEnded(job)) history.push([panel.STATUS[job.state], job.endedAt]);
    if (job.toldAt) history.push(["Agent notified", job.toldAt]);
    const note = job.error || job.warning || job.why;
    const holds = (job.holds || []).map(waitDetail);
    const cutoff = isWaiting(job) && job.priority === "cutoff" ? "Cutoff may interrupt lower-priority jobs on " + (machineOf(job.set.machine)?.name || "one eligible computer") + ". Interrupted jobs restart from scratch." : "";
    redraw(node, [job.id, rows, job.params, note, holds, cutoff, job.log, history], () => [
      el("section", null, el("h4", null, inBatch ? `Parameters of ${job.id}` : "Parameters"), el("dl", { class: "values" }, job.params.flatMap(([name, value]) => [el("dt", null, name), el("dd", null, value)]))),
      el("section", null, el("h4", null, "Run details"), el("dl", null, rows.flatMap(([name, value]) => [el("dt", null, name), el("dd", null, value)])),
        note ? el("p", { class: job.error ? "bad" : job.warning ? "warn" : "why" }, note) : "",
        holds.map((text) => el("p", { class: "why" }, text)),
        cutoff ? el("p", { class: "warn" }, cutoff) : ""),
      history.length && el("section", null, el("h4", null, "Run history"),
        el("ul", null, history.map(([label, at]) => el("li", null, label, el("small", null, moment(at)))))),
      el("section", { class: history.length ? "" : "wide" }, el("h4", null, "Run log"), job.log.length ? el("pre", null, job.log.join("\n")) : el("p", { class: "why" }, "Nothing yet.")),
    ]);
  }

  jobsPage.makeDetail = makeDetail;
})();
