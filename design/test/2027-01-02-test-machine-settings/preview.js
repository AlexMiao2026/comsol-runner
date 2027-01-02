// This experiment uses the five live layouts and their sample engine.
(() => {
  "use strict";
  const { $, el, button, gb, redraw, setText, liveSample, machineIcon } = panel;
  const span = (text, className = "") => el("span", { class: className }, text);
  const bold = text => el("b", null, text);
  const recordings = new Map();
  const windows = m => /Windows/i.test(m.system);
  const intervals = [2, 5, 10];
  let tab = "Memory";

  // Keep separate histories in this preview. Pausing one never suspends its live readings.
  const { subscribe } = sampleEngine;
  sampleEngine.subscribe = listen => subscribe(state => {
    for (const m of state.machines) {
      if (!recordings.has(m.id)) {
        recordings.set(m.id, {
          enabled: true, interval: m.id === "mac" ? 10 : state.recording.interval,
          history: state.memoryHistory[m.id] || []
        });
      }
      const record = recordings.get(m.id);
      const ram = m.ram;
      if (m.online && ram && record.enabled && ram.atMs >= (record.history.at(-1)?.[0] || 0) + record.interval * 1000) {
        record.history.push([ram.atMs, ram.usedMb, ram.totalMb, ram.pressure]);
        if (record.history.length > 1300) record.history.shift();
      }
      state.memoryHistory[m.id] = record.history;
      if (m.id === "win" && m.online) m.commit ??= { freeMb: 19 * 1024, limitMb: 77 * 1024, pressure: "normal" };
    }
    listen(state);
  });

  function readings(m) {
    const cpu = m.online && liveSample(m.cpuLoad);
    const gpu = m.online && liveSample(m.gpuLoad);
    const ram = panel.page("queue").memoryReading(m);
    const disk = m.online && m.diskTotal > 0;
    const load = sample => sample ? Math.round(sample.percent) + "%" : "—";
    return {
      cpu: load(cpu), gpu: load(gpu), ram, disk: disk ? gb(m.disk) : "—",
      diskFree: disk ? Math.round(100 * m.disk / m.diskTotal) + "%" : "—",
      commit: m.online && m.commit ? gb(m.commit.freeMb / 1024) : "—"
    };
  }

  function meter(kind, percent) {
    return el("span", { class: "track " + kind, "aria-hidden": "true" },
      el("i", { style: "width:" + (percent === "—" ? "0%" : percent) }));
  }

  function miniature(m, data) {
    const { cpu, gpu, ram, disk, commit } = data;
    const closed = panel.closedText(m);
    const pair = (label, value) => span([span(label), bold(value)], "pair");
    const gauge = (label, value, kind) => span([pair(label, value), meter(kind, value)], "mini-gauge");
    const head = span([machineIcon(m), bold(m.name), span(closed ? "Paused" : "Ready", "signal")], "mini-head");
    if (closed) {
      head.lastChild.classList.add("warn");
      setText(head.lastChild, !m.online ? "Offline" : m.paused ? "Paused" : m.stopping ? "Stopping" : "Low disk");
    }
    if (!m.online) return [head, span(closed, "notice")];
    return [head,
      pair("Job cores", m.booked + " / " + m.coreLimit),
      span([gauge("CPU", cpu, "cpu"), m.gpu && gauge("GPU", gpu, "gpu")], "processors"),
      span([pair(["RAM ", bold(ram.percent)], ram.usage), meter("ram", ram.percent)], "mini-gauge"),
      pair("RAM pressure", span(ram.level || "—", ram.tone)),
      pair("Disk free", disk),
      windows(m) && pair("Commit free", span(commit, m.commit && m.commit.pressure !== "normal" ? "warn" : ""))
    ];
  }

  function detail(m) {
    const record = recordings.get(m.id);
    const specs = panel.listed([m.chip, m.cores + " cores", m.gpu?.name, m.system]);
    const title = span([bold(m.name), span("COMSOL " + m.version)], "pair");
    if (!m.online) return [title, span(specs), span(panel.closedText(m), "warn")];
    const fixed = number => Number(number.toFixed(1));
    return [title, span(specs),
      span([span("In use"), span("Jobs"), span("Others"), span("Job limit"),
        span("Cores"), bold(fixed(m.use.cores)), bold(fixed(m.others.cores)), bold(m.coreLimit),
        span("RAM"), bold(gb(m.use.memory)), bold(gb(m.others.memory)), bold(gb(m.memoryLimit))], "breakdown"),
      span([span("Disk free"), bold(gb(m.disk) + " of " + gb(m.diskTotal))], "pair"),
      m.commit && span([span("Commit free"), bold(gb(m.commit.freeMb / 1024) + " of " + gb(m.commit.limitMb / 1024))], "pair"),
      span([span("Memory recording"), bold(record.enabled ? "Every " + record.interval + " s" : "Paused")], "pair")
    ];
  }

  function installTimeline(queue) {
    const size = queue.sizeLanes;
    queue.sizeLanes = lanes => {
      for (const m of lanes) {
        const row = $("lanes").entries.get(m.id).node;
        const original = row.querySelector("div.lane-name");
        let mini = row.querySelector(".mini");
        original.hidden = m.online !== undefined;
        if (!original.hidden) {
          row.querySelector(".machine-tip")?.remove();
          mini?.remove();
          continue;
        }
        if (!mini) {
          mini = button("", "lane-name mini", () => panel.show("settings", { machine: m.id }));
          const tip = el("span", { class: "machine-tip", role: "tooltip", id: "tip-" + m.id });
          mini.setAttribute("aria-describedby", tip.id);
          mini.onkeydown = e => { if (e.key === "Escape") tip.hidden = true; };
          original.after(mini, tip);
        }
        mini.setAttribute("aria-label", "Open " + m.name + " settings");
        const data = readings(m);
        redraw(mini, [m.name, m.online, panel.closedText(m), m.booked, m.coreLimit, data, m.commit?.pressure],
          () => miniature(m, data));
        const tip = mini.nextElementSibling;
        const describe = () => redraw(tip, [mini.drawn, m.memoryLimit, m.use, m.others, m.commit], () => detail(m));
        mini.onpointerenter = mini.onfocus = () => { tip.hidden = false; tip.drawn = null; describe(); };
        if (mini.matches(":hover, :focus-visible")) describe();
      }
      size(lanes);
    };
  }

  function summary(m, data) {
    const { cpu, gpu, ram, disk, diskFree } = data;
    const cell = (name, value, hint, kind, fill) =>
      el("div", { class: "metric " + kind }, span(name), bold(value), el("small", null, hint), meter(kind, fill));
    return [
      cell("CPU used", cpu, "System CPU use", "cpu", cpu),
      m.gpu && cell("GPU used", gpu, m.gpu.name, "gpu", gpu),
      cell("RAM used", ram.usage, ram.level ? span(ram.percent + " · " + ram.level + " pressure", ram.tone) : "No data", "ram", ram.percent),
      cell("Disk free", disk, m.online ? "of " + gb(m.diskTotal) : "No data", "disk", diskFree)
    ];
  }

  function recordingPanel(m) {
    const record = recordings.get(m.id);
    const toggle = button(el("i"), "switch", () => {
      record.enabled = !record.enabled;
      panel.draw();
    });
    toggle.setAttribute("role", "switch");
    toggle.setAttribute("aria-label", "Record memory use and pressure");
    const choices = intervals.map(seconds => button(seconds + " s", "", () => {
      record.interval = seconds;
      panel.draw();
    }));
    const setting = (label, hint, control) => el("div", { class: "setting" },
      el("div", null, el("h4", null, label), el("small", null, hint)), control);
    const hint = span("");
    const node = el("section", { class: "part recording" }, el("h3", null, "Memory recording"),
      setting("Record memory use and pressure", hint, toggle),
      setting("Sample interval", "Time between saved readings.", el("div", { class: "intervals", role: "group",
        "aria-label": "Sample interval" }, choices)));
    return { node, update(name) {
      toggle.setAttribute("aria-checked", String(record.enabled));
      setText(hint, record.enabled ? "Save history for " + name + " only." : "History paused. Live readings and protection stay on.");
      choices.forEach((choice, i) => {
        choice.disabled = !record.enabled;
        choice.setAttribute("aria-pressed", String(record.interval === intervals[i]));
      });
    }};
  }

  function machineCode(id) {
    const code = el("input", { type: "text", required: true, value: panel.state.machineCodes[id] || "" });
    const form = el("form", { class: "part" }, el("h3", null, "Machine code"),
      el("small", null, "This suffix identifies the computer in new run labels."),
      el("label", { class: "field" }, span("Code"), code), el("div", { class: "buttons" }, el("button", { type: "submit", class: "solid" }, "Save")));
    form.onsubmit = async event => {
      event.preventDefault();
      const result = await panel.send({ action: "machineCode", id, code: code.value });
      if (result.ok) code.value = panel.state.machineCodes[id];
    };
    return form;
  }

  function machineSections(card, m) {
    const [resources, schedule, connection] = card.querySelectorAll(":scope > .part");
    const stats = el("div", { class: "machine-summary overview" });
    card.querySelector(".machine-summary").replaceWith(stats);
    resources.querySelector("p").remove();
    schedule.querySelector(".setting:last-child").remove();
    const pressure = el("div", { class: "pressure-lines" });
    const protection = el("section", { class: "part protection" }, el("h3", null, "Memory pressure"), pressure);
    const bands = resources.querySelector(".pressure-fields");
    if (bands) {
      protection.append(bands.previousElementSibling, bands,
        el("small", null, "Hold delays new starts. Freeze and Stop apply only to jobs over their own RAM budget."));
      setText(resources.querySelector(":scope > small"), "A budget above installed RAM allows overlapping bookings.");
    }
    const recording = recordingPanel(m);
    const groups = { Resources: [resources, schedule], Memory: [protection, recording.node], Connection: [connection, machineCode(m.id)] };
    const tabs = el("div", { class: "machine-tabs", role: "group", "aria-label": "Computer settings" });
    for (const [name, parts] of Object.entries(groups)) {
      const pick = button(name, "", () => { tab = name; panel.draw(); });
      tabs.append(pick);
      card.append(...parts);
    }
    stats.after(tabs);
    return machine => {
      const data = readings(machine);
      redraw(stats, [data, machine.gpu, machine.diskTotal], () => summary(machine, data));
      const { ram, commit } = data;
      const line = (label, value, level, tone) => span([span(label), bold(value), span(level, "state " + tone)], "pressure-line");
      const sample = machine.online && liveSample(machine.ram);
      const free = sample ? gb((sample.totalMb - sample.usedMb) / 1024) + " free of " + gb(sample.totalMb / 1024) : "No data";
      const limit = machine.online && machine.commit;
      const level = limit && { normal: ["Normal", "good"], hold: ["High", "warn"], freeze: ["Very high", "warn"], stop: ["Critical", "bad"] }[limit.pressure];
      redraw(pressure, [free, ram.level, limit], () => [
        line("Physical RAM", free, ram.level || "—", ram.tone),
        windows(machine) && line("Windows Commit", limit ? commit + " free of " + gb(limit.limitMb / 1024) : "No data", ...(level || ["—", "plain"]))
      ]);
      recording.update(machine.name);
      for (const [index, [name, parts]] of Object.entries(groups).entries()) {
        tabs.children[index].setAttribute("aria-pressed", String(tab === name));
        parts.forEach(part => part.hidden = tab !== name);
      }
    };
  }

  function installSettings(page) {
    const draw = page.draw;
    const select = $("pref-select");
    const global = $("preferences").previousElementSibling;
    setText(global, "Global");
    $("pref-recording").hidden = $("pref-machineCodes").hidden = true;
    const updates = new WeakMap();
    page.draw = () => {
      draw();
      const machines = panel.state.machines;
      const computers = machines.map(m => ["computer:" + m.id, m.name]);
      const globals = [["timeline", "Timeline"], ["projectCodes", "Project codes"]];
      const group = (label, items) => el("optgroup", { label }, items.map(([value, name]) => new Option(name, value)));
      const value = select.value;
      if (!select.querySelector("optgroup")) {
        select.replaceChildren(group("Computers", computers), group("Global", globals));
        select.value = value;
      }
      for (const m of machines) {
        const pick = $("machine-picks").entries.get(m.id).node;
        const r = recordings.get(m.id);
        let note = pick.querySelector(".record-note");
        if (!note) pick.lastChild.append(note = el("small", { class: "record-note" }));
        setText(note, r.enabled ? "Recording every " + r.interval + " s" : "Recording paused");
      }
      const card = $("machines").firstElementChild;
      if (!card) return;
      const machine = panel.machineOf(card.dataset.machine);
      if (!updates.has(card)) updates.set(card, machineSections(card, machine));
      updates.get(card)(machine);
    };
  }

  const { start } = panel;
  panel.start = first => {
    installTimeline(panel.page("queue"));
    installSettings(panel.page("settings"));
    start(first);
  };
})();
