/* Settings: one card for each computer, with how it is reached and the most that jobs may use of it.
 * Every bar shows the limit and the hardware layout. A change counts at once and can be undone. */
(function () {
  "use strict";

  const { $, el, machineIcon, button, setText, redraw, keyed, closedText, plural, gb, listed, send } = panel;

  const page = panel.page("settings");

  // ------------------------------------------------------------------ parts of a card

  function numberField(name, save) {
    const input = el("input", { type: "number", min: 1, step: 1, required: true, "aria-label": name });
    let known;
    input.onkeydown = e => {
      if (e.key === "Escape") input.value = known;
      if (e.key === "Enter" || e.key === "Escape") input.blur();
    };
    input.onblur = async () => {
      const value = input.valueAsNumber;
      if (input.validity.valid && value !== known) await save(value);
      input.value = known;
    };
    return { input, update(n, max) {
      known = n;
      input.max = max;
      if (document.activeElement !== input) input.value = n;
    }};
  }

  function gauge(name, unit, save) {
    const field = numberField(name, save);
    const value = el("output");
    const use = el("small", { class: "in-use" });
    const range = el("input", { type: "range", min: 0, step: 1, "aria-label": name + " slider" });
    const bar = el("div", { class: "gauge-bar", "aria-hidden": "true" });
    const head = el("div", { class: "gauge-head" }, el("h4", null, name));
    head.append(field.input);
    head.append(value);
    if (unit !== "GB") head.append(use);
    const node = el("div", { class: "gauge" }, head, el("div", { class: "gauge-body" }, bar, range));
    let busy = false, minimum = 1;
    const chosen = () => Math.max(minimum, range.valueAsNumber);
    const show = (n) => {
      node.style.setProperty("--limit", Math.min(1, n / range.max));
      field.update(n, range.max);
      setText(value, unit === "GB" ? "GB of " + range.max + " GB" : "of " + range.max + " cores");
      range.setAttribute("aria-valuetext", n + " " + value.textContent);
    };
    range.addEventListener("input", () => { busy = true; range.value = chosen(); show(chosen()); });
    range.addEventListener("change", async () => { await save(chosen()); busy = false; panel.draw(); });
    return { node, field, update({ total, limit, used, others, min = 1 }) {
      minimum = min;
      range.max = total;
      node.style.setProperty("--total", total);
      node.style.setProperty("--used", Math.min(1, used / total));
      setText(use,"In use · Jobs "+Math.round(used)+" · Others "+Math.round(others));
      if (!busy) { range.value = Math.min(limit, total); show(limit); }
    }};
  }

  function toggle(label, save) {
    const node = el("button", { type: "button", role: "switch", class: "switch", "aria-label": label, on: { click: () => save(node.getAttribute("aria-checked") !== "true") } }, el("i"));
    return { node, update: (on) => node.setAttribute("aria-checked", String(on)) };
  }

  /* A text field that is sent when the owner leaves it or presses Enter. */
  function field(label, save, hint) {
    const input = el("input", { type: "text", spellcheck: false, "aria-label": label, placeholder: hint || "" });
    let known = "";
    input.addEventListener("change", () => { if (input.value.trim() && input.value.trim() !== known) save(input.value.trim()); else input.value = known; });
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") input.blur(); });
    return { node: el("label", { class: "field" }, el("span", null, label), input), update(text) { known = text; if (document.activeElement !== input && input.value !== text) input.value = text; } };
  }

  const preferences = [["timeline", "Timeline"], ["projectCodes", "Project codes"]];
  const { readings, windows } = panel;
  const span = (text, className = "") => el("span", { class: className }, text);
  const bold = text => el("b", null, text);

  let section = "";
  function choose(key) {
    section = key;
    $("settings-detail").scrollTop = 0;
    page.draw();
  }

  function preference(name, hint, control) {
    return el("div", { class: "setting" }, el("div", null, el("h4", null, name), el("small", null, hint)), control);
  }

  function codesCard(title) {
    const { projectCodes } = panel.state;
    const hint = "Each project has a unique code using letters A to Z.";
    const card = el("section", { class: "card" },
      el("header", null, el("h2", null, title), el("p", null, hint)));
    const input = value => el("input", { type: "text", spellcheck: false, required: true, value });
    const label = (name, control) => el("label", { class: "field" }, el("span", null, name), control);
    const submit = text => el("button", { class: "solid", type: "submit" }, text);
    const name = input("");
    const code = input("");
    const register = el("form", { class: "part" }, el("h3", null, "Register a project"),
      label("Project name", name), label("Code", code), el("div", { class: "buttons" }, submit("Register")));
    register.onsubmit = event => {
      event.preventDefault();
      send({ action: "registerProject", name: name.value, code: code.value });
    };
    card.append(register, el("div", { class: "part" }, el("h3", null, "Registered projects"),
      Object.entries(projectCodes).map(([code, name]) =>
        el("div", { class: "setting" }, el("b", null, code), el("span", null, name)))));
    return card;
  }

  function makePreferences(title, options) {
    if (section === "projectCodes") return codesCard(title);
    const change = (name, hint, key) => {
      const control = toggle(name, (value) => panel.changeTimeline({ [key]: value }));
      control.update(options[key]);
      return preference(name, hint, control.node);
    };
    const ram = change("Show RAM bars", "Align memory use with the run timeline.", "showRam");
    const body = el("section", { class: "card" },
      el("header", null, el("h2", null, title), el("p", null, "View preferences")));
    const range = el("select", { "aria-label": "Timeline range",
      on: { change: e => panel.changeTimeline({ minutes: Number(e.target.value) }) } });
    if (options.customSpan) range.append(el("option", { disabled: true, selected: true }, options.customSpan));
    for (const { minutes, choice } of options.spans) {
      range.append(el("option", { value: minutes, selected: choice.picked }, choice.name));
    }
    body.append(el("div", { class: "part" }, el("h3", null, "Display"),
      preference("Time range", "Choose how much history to show.", range), ram,
      change("Show next up", "Show eligible jobs for each computer.", "showNext"),
      change("Compress idle", "Shorten gaps between runs.", "compressIdle")));
    return body;
  }

  function status(m) {
    const closed = closedText(m);
    const tone = m.helperStopped || m.stopping ? "plain" : !m.online ? "bad" : closed ? "warn" : "good";
    return { tone, text: `${closed || (m.address ? "Connected" : "Ready")}${m.online ? `, COMSOL ${m.version}` : ""}` };
  }

  function summary(m, data) {
    const { cpu, gpu, ram, disk } = data;
    const cell = (name, value, hint, kind) =>
      el("div", { class: "metric " + kind }, span(name), bold(value), el("small", null, hint));
    return [
      cell("CPU used", cpu, "System CPU use", "cpu"),
      m.gpu && cell("GPU used", gpu, m.gpu.name, "gpu"),
      cell("RAM used", ram.usage, ram.level ? span(ram.percent + " · " + ram.level + " pressure", ram.tone) : "No data", "ram"),
      cell("Disk free", disk, m.online ? "of " + gb(m.diskTotal) : "No data", "disk")
    ];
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

  // ------------------------------------------------------------------ one computer

  function makeCard({ id }) {
    const set = (settings) => send(Object.assign({ action: "machine", machine: id }, settings));
    const head = el("header");
    const stats = el("div", { class: "machine-summary overview" });
    const name = field("Name", text => set({ name: text }));
    const local = el("p", { class: "local" }, el("b", null, "This computer"), el("span", null, "The runner works here and keeps the files of all jobs here."));
    const address = field("SSH address", (text) => set({ address: text }));
    const check = button("Check", "small", async () => {
      check.disabled = true;
      setText(check, "Checking…");
      await send({ action: "check", machine: id });
      check.disabled = false;
      setText(check, "Check");
    });
    const comsol = field("COMSOL folder", (text) => set({ comsol: text }));
    const folder = field("Job folder", (text) => set({ folder: text }));
    const cores = gauge("CPU cores", "", (coreLimit) => set({ coreLimit }));
    cores.node.classList.add("cpu-budget");
    const topology = cores.node.querySelector(".gauge-bar");
    const coreLabels = el("div", { class: "core-labels" });
    cores.node.append(coreLabels);
    const booked = el("strong");
    const left = el("span");
    const memory = gauge("Memory budget", "GB", (memoryLimit) => set({ memoryLimit }));
    const stop = numberField("Stop", memoryStopPercent => set({ memoryStopPercent }));
    const hold = numberField("Hold", memoryHoldPercent => set({ memoryHoldPercent }));
    const freeze = numberField("Freeze", memoryFreezePercent => set({ memoryFreezePercent }));
    const normal = el("span");
    memory.node.classList.add("ram-budget");
    const rail = memory.node.querySelector(".gauge-body");
    const physical = span("", "physical-label"), virtual = span("", "virtual-label");
    memory.node.append(el("div", { class: "zone-labels" }, physical, virtual));
    let ramSize, maximum;
    virtual.title = "Extra booking capacity above physical RAM.";
    const fields = [["Hold", hold], ["Freeze", freeze], ["Stop", stop]];
    const markers = fields.map(([name, field]) => {
      const mark = el("i", { class: "mark memory" + name, "aria-hidden": "true" });
      rail.append(mark);
      const paint = n => {
        if (!(n >= 1 && n <= 100)) return;
        mark.style.left = (n * ramSize / maximum) + "%";
        field.input.title = name + " · " + n + "% of physical RAM · " + Number((ramSize * n / 100).toFixed(2)) + " GB";
        if (name === "Hold") setText(normal, "Normal ≤ " + n + "%");
      };
      const preview = () => paint(field.input.valueAsNumber);
      field.input.addEventListener("input", preview);
      field.input.addEventListener("blur", () => requestAnimationFrame(preview));
      return n => paint(document.activeElement === field.input ? field.input.valueAsNumber : n);
    });
    const bands = el("div", { class: "pressure-fields" }, normal,
      ...fields.map(([label, entry]) => el("label", { class: "memory" + label }, label + " > ", entry.input, "%")));
    const gpu = toggle("COMSOL may use the GPU", (gpuAllowed) => set({ gpuAllowed }));
    const gpuText = el("span");
    const gpuLine = preference("GPU", gpuText, gpu.node);
    const keep = el("input", { type: "number", min: 1, step: 1, "aria-label": "GB of disk to keep free" });
    keep.addEventListener("change", () => { keep.blur(); if (Number(keep.value) > 0) set({ diskKeep: Number(keep.value) }); else panel.draw(); });
    const diskLine = preference("Keep disk space free", "Minimum free space before starting a job",
      el("label", null, "keep ", keep, " GB free"));
    const takes = toggle("Accept new jobs", (on) => set({ paused: !on }));
    const remove = button("Remove", "small plain", () => send({ action: "remove", machine: id }));
    const pressure = el("div", { class: "pressure-lines" });
    const commitInfo = el("div", { class: "pressure-lines" });
    const recording = el("section", { class: "part recording" });
    const limits = el("section", { class: "part limits" },
      el("h3", null, "Resource limits"), cores.node, memory.node,
      el("div", { class: "ram-section" }, el("h4", null, "Physical RAM protection"), pressure),
      bands, el("small", null, "Hold delays new starts. A job over its own booking gets a warning. Only those jobs can be frozen or stopped."));
    memory.node.querySelector(".gauge-head").append(el("div", { class: "booking-totals" }, booked, left));
    const scheduling = el("div", { class: "part" }, el("h3", null, "Scheduling"),
      preference("Accept new jobs", "Current jobs keep running when paused.", takes.node), gpuLine, diskLine, commitInfo);
    const connection = el("div", { class: "part" },
      el("div", { class: "connection" }, el("h3", null, "Connection"), check, remove),
      name.node, local, address.node, comsol.node, folder.node);
    return {
      node: el("section", { class: "card", "data-machine": id }, head, stats, limits, scheduling, recording, connection, machineCode(id)),
      update(m) {
        const { text, tone } = status(m);
        const groups = m.coreGroups;
        const threads = groups.reduce((sum, group) => sum + group.threads, 0);
        const about = listed([m.chip, plural(m.cores, "core"), plural(threads, "thread"), gb(m.memory), m.gpu ? m.gpu.name : "", m.system]);
        redraw(head, [m.name, about, text, tone, m.address], () => [machineIcon(m),
          el("div", null, el("div", { class: "identity" }, el("h2", null, m.name), el("span", { class: `state ${tone}` }, text)),
            el("p", null, about)), panel.helperControl(m)]);
        const data = readings(m);
        redraw(stats, [data, m.gpu, m.diskTotal], () => summary(m, data));
        const { ram, commit } = data;
        const line = (label, value, level, tone) => span([span(label), bold(value), span(level, "state " + tone)], "pressure-line");
        const limit = m.online && m.commit;
        const level = limit && panel.pressure[limit.pressure];
        redraw(pressure, [ram], () => [span([bold(ram.usage),span(ram.percent + " · " + ram.level,ram.tone)],"ram-now")]);
        commitInfo.hidden = !windows(m);
        redraw(commitInfo, [limit], () => [
          line("Windows Commit", limit ? commit + " free of " + gb(limit.limitMb / 1024) : "No data", ...(level || ["—", "plain"]))
        ]);
        redraw(recording, [m.name, m.recording], () => {
          const { enabled, interval } = m.recording;
          const save = changes => send({ action: "record", machine: id, enabled, interval, ...changes });
          const label = "Record memory use and pressure";
          const control = toggle(label, enabled => save({ enabled }));
          control.update(enabled);
          const choices = [2, 5, 10].map(seconds => {
            const pick = button(seconds + " s", "", () => save({ interval: seconds }));
            pick.disabled = !enabled;
            pick.setAttribute("aria-pressed", String(interval === seconds));
            return pick;
          });
          return [el("h3", null, "Memory recording"),
            preference(label, enabled ? "Save history for " + m.name + " only." : "History paused. Live readings and protection stay on.", control.node),
            preference("Sample interval", "Time between saved readings.",
              el("div", { class: "intervals", role: "group", "aria-label": "Sample interval" }, choices))];
        });
        local.hidden = Boolean(m.address);
        address.node.hidden = !m.address;
        remove.hidden = !m.address;
        name.update(m.name);
        if (m.address) address.update(m.address);
        comsol.update(m.comsol);
        folder.update(m.folder);
        cores.node.style.setProperty("--first", 100 * groups[0].cores / m.cores + "%");
        redraw(topology, groups, () => groups.flatMap(({ cores, threads }, index) =>
          Array.from({ length: cores }, () => el("span", { class: "core type" + index },
            Array.from({ length: threads / cores }, () => el("i"))))));
        redraw(coreLabels, groups, () => groups.map(({ name, cores, threads }, index) =>
          span(cores + " " + name + " · " + plural(threads, "thread"), "type" + index)));
        ramSize = m.memory;
        maximum = Math.floor(ramSize * 1.5);
        memory.node.style.setProperty("--physical", 100 * ramSize / maximum + "%");
        setText(physical, ramSize + " GB physical");
        setText(virtual, "+" + (maximum - ramSize) + " GB virtual");
        [m.memoryHoldPercent, m.memoryFreezePercent, m.memoryStopPercent].forEach((n, i) => markers[i](n));
        cores.update({ total: m.cores, limit: m.coreLimit, used: m.use.cores, others: m.others.cores });
        const reserved = panel.state.jobs.filter(j => j.machine === id && ["running", "stopping"].includes(j.state))
          .reduce((sum, j) => sum + j.memory, 0);
        setText(booked, reserved + " GB booked");
        setText(left, Math.max(0, m.memoryLimit - reserved) + " GB left");
        memory.update({ total: maximum, limit: m.memoryLimit, used: reserved, others: 0 });
        hold.update(m.memoryHoldPercent, 100);
        freeze.update(m.memoryFreezePercent, 100);
        stop.update(m.memoryStopPercent,100);
        gpu.node.hidden = !m.gpu;
        gpu.update(m.gpuAllowed);
        setText(gpuText, m.gpu ? `${m.gpu.name}, ${m.gpu.memory} GB, one job at a time${m.gpuInUse ? ", in use" : ""}` : "None that COMSOL can use");
        if (document.activeElement !== keep && Number(keep.value) !== m.diskKeep) keep.value = m.diskKeep;
        takes.update(!m.paused);
      },
    };
  }

  // ------------------------------------------------------------------ another computer

  const form = $("add-form");

  function showForm(open) {
    form.hidden = !open;
    document.querySelector(".settings-nav").inert = open;
    $("machines").hidden = $("pref-detail").hidden = open;
    $("settings-detail").scrollTop = 0;
    if (open) $("new-name").focus();
    else form.reset();
  }

  $("add-machine").addEventListener("click", () => showForm(true));
  const cancel = $("add-cancel");
  cancel.addEventListener("click", () => {
    showForm(false);
    $("add-machine").focus();
  });
  form.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || event.isComposing || cancel.disabled) return;
    event.preventDefault();
    cancel.click();
  });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const go = $("add-connect");
    cancel.disabled = go.disabled = true;
    setText(go, "Connecting…");
    const result = await send({ action: "connect", name: $("new-name").value.trim(), address: $("new-address").value.trim() });
    cancel.disabled = go.disabled = false;
    setText(go, "Connect");
    if (result.ok) showForm(false);
  });

  $("pref-select").addEventListener("change", e => choose(e.target.value));
  for (const [key, name] of preferences) {
    const icon = key === "projectCodes" ? panel.icon("toprojects")
      : el("span", { class: `pref-icon ${key}`, "aria-hidden": "true" });
    const node = button([icon, name, panel.icon("chevron")],
      "pref-pick", () => choose(key));
    node.id = `pref-${key}`;
    $("preferences").append(node);
  }

  page.arrive = ({ machine, section }) => {
    if (!form.hidden) showForm(false);
    choose(machine ? "computer:" + machine : section);
    window.scrollTo(0, 0);
    if (machine) $("machines").querySelector(".helper")?.focus({ preventScroll: true });
  };

  page.draw = () => {
    const { machines } = panel.state;
    const computers = machines.map(m => [`computer:${m.id}`, m.name]);
    const sections = [...computers, ...preferences];
    if (!sections.some(([key]) => key === section)) section = sections[0][0];
    const group = (label, items) => el("optgroup", { label }, items.map(([value, name]) => new Option(name, value)));
    redraw($("pref-select"), sections, () => [group("Computers", computers), group("Global", preferences)]);
    $("pref-select").value = section;
    keyed($("machine-picks"), machines, m => m.id, ({ id }) => {
      const key = `computer:${id}`;
      const node = button("", "pref-pick", () => choose(key));
      return { node, update(m) {
        const { text, tone } = status(m);
        const note = m.recording.enabled ? "Recording every " + m.recording.interval + " s" : "Recording paused";
        redraw(node, [m.name, text, tone, note], () => [machineIcon(m),
          el("span", null, el("b", null, m.name), el("small", { class: tone }, text), el("small", { class: "record-note" }, note))]);
        node.setAttribute("aria-pressed", String(section === key));
      } };
    });
    for (const [key] of preferences) $(`pref-${key}`).setAttribute("aria-pressed", String(section === key));
    keyed($("machines"), machines.filter(m => `computer:${m.id}` === section), m => m.id, makeCard);
    const selected = preferences.find(([key]) => key === section);
    const options = panel.timelineOptions();
    const stamp = section === "projectCodes" ? [section, panel.state.projectCodes] : [section, options];
    redraw($("pref-detail"), stamp,
      () => selected ? makePreferences(selected[1], options) : null);
  };
})();
