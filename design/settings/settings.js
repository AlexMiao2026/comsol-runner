/* Settings: one card for each computer, with how it is reached and the most that jobs may use of it.
 * Every bar shows the limit and what is in use now. A change counts at once and can be undone. */
(function () {
  "use strict";

  const { $, el, machineIcon, button, setText, redraw, keyed, closedText, plural, gb, listed, send } = panel;

  const page = panel.page("settings");

  // ------------------------------------------------------------------ parts of a card

  /* The handle marks the limit for jobs. The fill shows what is in use. */
  function gauge(name, unit, save) {
    const value = el("output");
    const use = el("small", { class: "in-use" });
    const bar = el("div", { class: "gauge-bar", "aria-hidden": "true" });
    /* It begins at 0, so that the handle stands at the end of what may be used. The least is 1. */
    const range = el("input", { type: "range", min: 0, step: 1 });
    const chosen = () => (range.value = Math.max(1, range.value));
    let busy = false;
    let last = null;
    const node = el("div", { class: "gauge" }, el("div", { class: "gauge-head" }, el("h4", null, name), value, use), el("div", { class: "gauge-body" }, bar, range));
    const show = (limit) => {
      const { total } = last;
      node.style.setProperty("--limit", limit / total);
      setText(value, `${limit} of ${total}${unit ? ` ${unit}` : ""}`);
      range.setAttribute("aria-valuetext", `${limit} of ${total} ${unit || name.toLowerCase()}`);
    };
    range.addEventListener("input", () => { busy = true; show(chosen()); });
    range.addEventListener("change", async () => { await save(chosen()); busy = false; panel.draw(); });
    return {
      node,
      update({ total, limit, used, others }) {
        last = { total };
        range.max = total;
        range.setAttribute("aria-label", `Most ${name.toLowerCase()} for jobs`);
        node.style.setProperty("--total", total);
        node.style.setProperty("--used", Math.min(1, used / total));
        node.style.setProperty("--others", Math.min(1, others / total));
        node.classList.toggle("fine", total > 40);
        redraw(use, [Math.round(used), Math.round(others)], () => ["In use:", el("i", { class: "key used" }), `Jobs ${Math.round(used)}`, el("i", { class: "key others" }), `others ${Math.round(others)}`]);
        if (busy) return;
        if (Number(range.value) !== limit) range.value = limit;
        show(limit);
      },
    };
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

  const preferences = [["recording", "Memory recording"], ["timeline", "Timeline"],
    ["projectCodes", "Project codes"], ["machineCodes", "Machine codes"]];
  let section = "";
  function choose(key) {
    section = key;
    $("settings-detail").scrollTop = 0;
    page.draw();
  }

  function summary() {
    const { enabled, interval } = panel.state.recording;
    return enabled ? `Usage and pressure · Every ${interval} seconds` : "Recording is paused";
  }

  function preference(name, hint, control) {
    return el("div", { class: "setting" }, el("div", null, el("h4", null, name), el("small", null, hint)), control);
  }

  function codesCard(title) {
    const { machines, projectCodes, machineCodes } = panel.state;
    const project = section === "projectCodes";
    const hint = project ? "Each project has a unique code using letters A to Z." :
      "The suffix records the computer that ran the job. Changes apply to new runs.";
    const card = el("section", { class: "card" },
      el("header", null, el("h2", null, title), el("p", null, hint)));
    const input = value => el("input", { type: "text", spellcheck: false, required: true, value });
    const label = (name, control) => el("label", { class: "field" }, el("span", null, name), control);
    const submit = text => el("button", { class: "solid", type: "submit" }, text);
    if (project) {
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
    } else {
      for (const { id, name } of machines) {
        const code = input(machineCodes[id] || "");
        const form = el("form", { class: "part" }, el("h3", null, name + " · " + id),
          label("Code", code), el("div", { class: "buttons" }, submit("Save")));
        form.onsubmit = event => {
          event.preventDefault();
          send({ action: "machineCode", id, code: code.value });
        };
        card.append(form);
      }
    }
    return card;
  }

  function makePreferences(title, options, recording) {
    if (section === "projectCodes" || section === "machineCodes") return codesCard(title);
    const change = (name, hint, key) => {
      const control = toggle(name, (value) => panel.changeTimeline({ [key]: value }));
      control.update(options[key]);
      return preference(name, hint, control.node);
    };
    const ram = change("Show RAM bars", "Align memory use with the run timeline.", "showRam");
    const body = el("section", { class: "card" },
      el("header", null, el("h2", null, title), el("p", null, section === "recording" ? summary() : "View preferences")));
    if (section === "timeline") {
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
    } else {
      const record = (enabled, interval) => send({ action: "record", enabled, interval });
      const label = "Record memory use and pressure";
      const control = toggle(label, enabled => record(enabled, recording.interval));
      control.update(recording.enabled);
      const intervals = el("div", { class: "intervals", role: "group", "aria-label": "Sampling interval" });
      for (const seconds of [2, 5, 10]) {
        const pick = button(`${seconds} s`, "", () => record(recording.enabled, seconds));
        pick.setAttribute("aria-pressed", String(seconds === recording.interval));
        intervals.append(pick);
      }
      body.append(el("div", { class: "part" }, el("h3", null, "History"),
        preference(label, "Collect samples while the engine is running.", control.node),
        preference("Sample interval", "Time between system measurements", intervals), ram));
      const levels = [["Normal", "10% or more available", "good"], ["Hold new jobs", "5% to under 10% available", "warn"],
        ["Pause a job", "3% to under 5% available", "warn"], ["Stop a job", "Under 3% available", "bad"]];
      body.append(el("div", { class: "part" }, el("h3", null, "Pressure levels"),
        el("small", null, "RAM pressure follows free physical memory. Windows also checks free Commit separately. Either can pause jobs."),
        levels.map(([name, text, tone]) => el("div", { class: "setting" },
          el("b", { class: `state ${tone}` }, name), el("small", null, text)))));
    }
    return body;
  }

  function status(m) {
    const closed = closedText(m);
    const tone = m.helperStopped || m.stopping ? "plain" : !m.online ? "bad" : closed ? "warn" : "good";
    return { tone, text: `${closed || (m.address ? "Connected" : "Ready")}${m.online ? `, COMSOL ${m.version}` : ""}` };
  }

  function metric(name, value, hint, fill) {
    const bar = el("i");
    bar.style.width = `${fill * 100}%`;
    return el("div", { class: "metric" }, el("span", null, name), el("b", null, value), el("small", null, hint),
      el("div", { class: "meter", "aria-hidden": "true" }, bar));
  }

  function metrics(m) {
    const cpu = Math.round(m.use.cores);
    const { ram } = m;
    const percent = ram ? ram.usedMb / ram.totalMb : 0;
    const [name, tone] = ram ? { normal: ["Normal", "good"], hold: ["High", "warn"],
      freeze: ["Very high", "warn"], stop: ["Critical", "bad"] }[ram.pressure] : ["", "plain"];
    return [
      metric("Job CPU use", m.online ? `${cpu} of ${m.cores} cores` : "No data", m.online ? `Other apps use ${plural(Math.round(m.others.cores), "core")}` : "—", cpu / m.cores),
      metric("RAM used", ram ? `${(ram.usedMb / 1024).toFixed(1)} / ${gb(ram.totalMb / 1024)}` : "No data",
        el("span", { class: tone }, ram ? `${Math.round(percent * 100)}% · ${name} pressure` : "—"), percent),
      metric("Free disk space", `${gb(m.disk)} of ${gb(m.diskTotal)}`, `${Math.round(100 * m.disk / m.diskTotal)}% free`, m.disk / m.diskTotal),
    ];
  }

  // ------------------------------------------------------------------ one computer

  function makeCard({ id }) {
    const set = (settings) => send(Object.assign({ action: "machine", machine: id }, settings));
    const head = el("header");
    const stats = el("div", { class: "machine-summary" });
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
    const cores = gauge("Cores", "", (coreLimit) => set({ coreLimit }));
    const memory = gauge("Memory", "GB", (memoryLimit) => set({ memoryLimit }));
    const gpu = toggle("COMSOL may use the GPU", (gpuAllowed) => set({ gpuAllowed }));
    const gpuText = el("span");
    const gpuLine = preference("GPU", gpuText, gpu.node);
    const keep = el("input", { type: "number", min: 1, step: 1, "aria-label": "GB of disk to keep free" });
    keep.addEventListener("change", () => { keep.blur(); if (Number(keep.value) > 0) set({ diskKeep: Number(keep.value) }); else panel.draw(); });
    const diskLine = preference("Keep disk space free", "Minimum free space before starting a job",
      el("label", null, "keep ", keep, " GB free"));
    const takes = toggle("Accept new jobs", (on) => set({ paused: !on }));
    const remove = button("Remove", "small plain", () => send({ action: "remove", machine: id }));
    const recordSummary = el("span");
    const commit = el("p");

    return {
      node: el("section", { class: "card", "data-machine": id }, head, stats,
        el("div", { class: "part" }, el("h3", null, "Resource limits"), commit,
          el("small", null, "Drag the white line to set the most jobs may use."), cores.node, memory.node, gpuLine, diskLine),
        el("div", { class: "part" }, el("h3", null, "Scheduling"),
          preference("Accept new jobs", "Current jobs keep running when paused.", takes.node),
          preference("Memory recording", recordSummary, button("Configure", "small", () => choose("recording")))),
        el("div", { class: "part" }, el("div", { class: "connection" }, el("h3", null, "Connection"), check, remove),
          name.node, local, address.node, comsol.node, folder.node)),
      update(m) {
        const { text, tone } = status(m);
        const about = listed([m.chip, plural(m.cores, "core"), gb(m.memory), m.gpu ? m.gpu.name : "", m.system]);
        redraw(head, [m.name, about, text, tone, m.address], () => [machineIcon(m),
          el("div", null, el("div", { class: "identity" }, el("h2", null, m.name), el("span", { class: `state ${tone}` }, text)),
            el("p", null, about)), panel.helperControl(m)]);
        redraw(stats, [m.use.cores, m.others.cores, m.ram?.usedMb, m.ram?.pressure, m.disk, m.diskTotal], () => metrics(m));
        setText(commit, m.commit ? `Commit · ${gb(m.commit.freeMb / 1024)} free of ${gb(m.commit.limitMb / 1024)}` : "Commit unavailable");
        setText(recordSummary, summary());
        local.hidden = Boolean(m.address);
        address.node.hidden = !m.address;
        remove.hidden = !m.address;
        name.update(m.name);
        if (m.address) address.update(m.address);
        comsol.update(m.comsol);
        folder.update(m.folder);
        cores.update({ total: m.cores, limit: m.coreLimit, used: m.use.cores, others: m.others.cores });
        memory.update({ total: m.memory, limit: m.memoryLimit, used: m.use.memory, others: m.others.memory });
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
    const icon = key === "projectCodes" ? panel.icon("toprojects") : key === "machineCodes" ? panel.icon("windows")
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
    const { machines, recording } = panel.state;
    const sections = [...machines.map(m => [`computer:${m.id}`, m.name]), ...preferences];
    if (!sections.some(([key]) => key === section)) section = sections[0][0];
    redraw($("pref-select"), sections, () => sections.map(([value, name]) => el("option", { value }, name)));
    $("pref-select").value = section;
    keyed($("machine-picks"), machines, m => m.id, ({ id }) => {
      const key = `computer:${id}`;
      const node = button("", "pref-pick", () => choose(key));
      return { node, update(m) {
        const { text, tone } = status(m);
        redraw(node, [m.name, text, tone], () => [machineIcon(m),
          el("span", null, el("b", null, m.name), el("small", { class: tone }, text))]);
        node.setAttribute("aria-pressed", String(section === key));
      } };
    });
    for (const [key] of preferences) $(`pref-${key}`).setAttribute("aria-pressed", String(section === key));
    keyed($("machines"), machines.filter(m => `computer:${m.id}` === section), m => m.id, makeCard);
    const selected = preferences.find(([key]) => key === section);
    const options = panel.timelineOptions();
    const stamp = section === "machineCodes" ? [section, sections, panel.state.machineCodes]
      : section === "projectCodes" ? [section, panel.state.projectCodes] : [section, options, recording];
    redraw($("pref-detail"), stamp,
      () => selected ? makePreferences(selected[1], options, recording) : null);
  };
})();
