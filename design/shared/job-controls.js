/* Editable fields and commands used by Queen and Jobs. */
(function () {
  "use strict";

  const { $, el, svg, button, redraw, isActive, isWaiting, send, plural, span, jobOf, PRIORITY } = panel;
  const CORES = [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 24, 32, 48, 64];
  const MEMORY = [4, 8, 16, 24, 32, 48, 64, 96, 128, 192, 256];
  const warning = "Cutoff may interrupt lower-priority jobs.";
  const menu = $("priority-menu");

  function priorityMark(priority) {
    const bars = [4, 7, 11].map((height, i) => svg("rect", {
      x: i * 4, y: 12 - height, width: 3, height, class: i > ["low", "medium", "high"].indexOf(priority) ? "idle" : "",
    }));
    return svg("svg", { class: "priority-mark priority-" + priority, viewBox: "0 0 12 12", "aria-hidden": "true" },
      priority === "cutoff" ? svg("path", { d: "M7 0 1 7h4l-1 5 7-8H7Z" }) : bars);
  }

  function priorityLabel(priority) {
    return el("span", { class: "priority-label priority-" + priority }, priorityMark(priority), PRIORITY[priority] || "Unknown");
  }

  function edit(jobs, change) {
    const expected = jobs.filter((j) => !("gpu" in change) || j.canUseGpu)
      .map(({ id, state, priority, set, keepModel, canUseGpu }) => ({ id, state, priority, set, keepModel, canUseGpu }));
    return send({ action: "guardedSet", expected, change });
  }

  /* Hold the displayed jobs through a pointer or keyboard edit. Every redraw gets a fresh snapshot. */
  function bindEdit(node, settings, beforeChange) {
    let shown, editing = false;
    node.addEventListener("pointerdown", () => { editing = true; });
    node.addEventListener("keydown", (event) => { editing = event.key !== "Escape" && event.key !== "Tab"; });
    node.addEventListener("blur", () => { editing = false; });
    node.addEventListener("change", () => {
      editing = false;
      const change = settings(node.value);
      beforeChange?.();
      edit(shown, change);
    });
    return (jobs) => {
      if (editing) return false;
      shown = jobs;
      return true;
    };
  }

  function choice(label, settings, beforeChange) {
    const node = el("select", { "aria-label": label });
    const show = bindEdit(node, settings, beforeChange);
    return {
      node,
      update(options, value, jobs) {
        if (!show(jobs)) return;
        redraw(node, options, () => options.map(([v, text]) => new Option(text, v)));
        if (node.value !== value) node.value = value;
      },
    };
  }

  /* The value that all these jobs have, or "mixed". */
  function common(jobs, read) {
    const values = new Set(jobs.map(read));
    return values.size === 1 ? [...values][0] : "mixed";
  }

  function resource(field, jobs, key, options, limit, unit) {
    const max = Math.max(...panel.state.machines.map((m) => m[limit]));
    const fixed = common(jobs, (j) => j.set[key]);
    const planned = common(jobs, (j) => panel.nextUp.get(j.id)?.[key]);
    const auto = Number.isFinite(planned) ? `Auto ~${planned}${unit}` : "Auto";
    const values = options.filter((n) => n <= max);
    if (Number.isFinite(fixed) && !values.includes(fixed)) values.push(fixed);
    const mixed = fixed === "mixed" ? [["mixed", "Different"]] : [];
    field.update([["", auto], ...mixed, ...values.map((n) => [String(n), n + unit])], String(fixed || ""), jobs);
  }

  function memoryAndGpu(fields, jobs) {
    resource(fields.memory, jobs, "memory", MEMORY, "memoryLimit", " GB");
    const fixed = common(jobs, (j) => j.set.gpu);
    const mixed = fixed === "mixed" ? [["mixed", "Different"]] : [];
    fields.gpu.update([["", "Auto"], ...mixed, ["on", "On"], ["off", "Off"]], fixed || "", jobs);
  }


  function makeFields(beforeChange) {
    const fields = {
      machine: choice("Platform", (value) => ({ machine: value || null }), beforeChange),
      cores: choice("CPU cores", (value) => ({ cores: Number(value) || null }), beforeChange),
      memory: choice("Memory", (value) => ({ memory: Number(value) || null }), beforeChange),
      gpu: choice("GPU", (value) => ({ gpu: value || null }), beforeChange),
      priority: choice("Priority", (priority) => ({ priority }), beforeChange),
    };
    const priority = fields.priority.node;
    priority.className = "priority";
    priority.title = warning;
    fields.priority.wrapper = el("span", { class: "priority-select" }, el("i"), priority);
    return fields;
  }

  function updateFields(fields, waiting) {
    const { priority, set } = waiting[0];
    fields.machine.update([["", "Any"], ...panel.state.machines.map((m) => [m.id, m.name])], set.machine || "", waiting);
    fields.priority.update(Object.entries(PRIORITY), priority, waiting);
    const wrapper = fields.priority.wrapper;
    if (wrapper.dataset.level !== priority) {
      wrapper.dataset.level = priority;
      wrapper.className = "priority-select priority-" + priority;
      wrapper.firstElementChild.replaceWith(priorityMark(priority));
      for (const option of fields.priority.node.options) option.className = "priority priority-" + option.value;
    }
    resource(fields.cores, waiting, "cores", CORES, "coreLimit", "");
    memoryAndGpu(fields, waiting);
  }

  /* Removing waiting jobs can be undone, so it needs no question. Stopping running ones cannot. */
  function askStop(ids) {
    const jobs = ids.map(jobOf).filter((j) => j && (isActive(j) || isWaiting(j)));
    const running = jobs.filter(isActive);
    const list = jobs.map((j) => j.id);
    if (!running.length) {
      if (list.length) send({ action: "stop", jobs: list });
      return;
    }
    const dialog = $("stop-dialog");
    const note = el("input", { type: "text", maxLength: 200, placeholder: "The gap must be 0.4 mm" });
    const stop = (keep) => {
      dialog.close();
      send(Object.assign({ action: "stop", jobs: list, keep }, note.value.trim() ? { note: note.value.trim() } : {}));
    };
    const [first] = running;
    const canKeep = running.every(job => !job.python);
    const waiting = jobs.length - running.length;
    dialog.replaceChildren(
      el("h2", { id: "stop-title" }, jobs.length === 1 ? `Stop ${first.name}?` : `Stop ${plural(jobs.length, "run")}?`),
      el("p", null, running.length === 1 ? `${first.id} has run for ${span(panel.state.now - first.start)} and is at ${first.percent}%.` : `${running.length} of them run now.`,
        waiting ? ` ${waiting} ${waiting === 1 ? "waits and leaves" : "wait and leave"} the queue.` : ""),
      el("label", null, `Tell ${[...new Set(jobs.map((j) => j.agent))].join(" and ")} why`, note),
      el("div", { class: "buttons" }, button("Cancel", "", () => dialog.close()),
        button(canKeep ? "Stop, keep nothing" : "Stop", "danger", () => stop(false)),
        canKeep ? button("Stop, keep the solved steps", "danger solid", () => stop(true)) : ""));
    dialog.showModal();
  }

  function placeNear(box, x, y) {
    const size = box.getBoundingClientRect();
    box.style.left = `${Math.max(8, x + 12 + size.width < innerWidth ? x + 12 : x - size.width - 12)}px`;
    box.style.top = `${Math.max(8, Math.min(innerHeight - size.height - 8, y + 10))}px`;
  }

  // ------------------------------------------------------------------ priority menu

  function showPriority(entry, node, event) {
    if (!entry?.waiting.length) return;
    const buttons = Object.entries(PRIORITY).map(([priority, label]) => {
      const item = button("Set to " + label, "", () => {
        menu.hidePopover();
        if (priority !== entry.priority) edit(entry.waiting, { priority });
      });
      item.prepend(priorityMark(priority));
      item.setAttribute("role", "menuitemradio");
      item.setAttribute("aria-checked", String(priority === entry.priority));
      item.tabIndex = -1;
      return item;
    });
    menu.replaceChildren(el("b", null, entry.id + " · Priority"), ...buttons, el("small", null, warning));
    menu.showPopover();
    const box = node.getBoundingClientRect();
    placeNear(menu, event?.clientX ?? box.left, event?.clientY ?? box.bottom);
    menu.querySelector('[aria-checked="true"]').focus();
  }

  menu.addEventListener("keydown", (event) => {
    const items = [...menu.querySelectorAll("button")];
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (event.key === "Tab") menu.hidePopover();
    if (!step) return;
    event.preventDefault();
    items[(items.indexOf(event.target) + step + items.length) % items.length].focus();
  });

  Object.assign(panel, { CORES, choice, bindEdit, makeFields, updateFields, priorityMark, priorityLabel, askStop, showPriority, placeNear });
})();
