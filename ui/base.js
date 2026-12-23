/* COMSOL runner panel, shared part: the last state received, what this window shows, helpers for
 * the page, words for times and sizes, dragging, and the way to send a command.
 *
 * The panel decides nothing itself. Plan, reasons and warnings come from the engine, so the command
 * line shows the same answers. */
window.panel = (function () {
  "use strict";

  const PRIORITY = { high: "High", normal: "Normal", low: "Low" };
  const HUES = 5; // colours for projects, the rest are grey

  const panel = {
    PRIORITY,
    state: null,
    jobs: new Map(),
    view: {
      page: "queue",
      open: null, // id of the job or batch whose details are shown
      run: null, // id of the run shown in an open batch
      ticked: new Set(), // ids of jobs and batches
      state: "", project: "", text: "", allEnded: false,
      minutes: 0, // on the time axis, 0 for all
      folder: null, // id of the open folder
      folders: new Set(), // ids of ticked folders
      kinds: new Set(), // of files to delete
    },
    /* While something is dragged: its job ids, and what the queue would be after a drop here. */
    moving: [],
    preview: null,
    draw() {},
  };

  // ------------------------------------------------------------------ page

  const $ = (id) => document.getElementById(id);

  function fill(node, props, children) {
    for (const [key, value] of Object.entries(props || {})) {
      if (key === "on") Object.entries(value).forEach(([type, run]) => node.addEventListener(type, run));
      else if (key === "class") node.setAttribute("class", value);
      else if (key in node && !key.startsWith("aria") && !(node instanceof SVGElement)) node[key] = value;
      else node.setAttribute(key, value);
    }
    node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== ""));
    return node;
  }

  const el = (tag, props, ...children) => fill(document.createElement(tag), props, children);
  const svg = (tag, props, ...children) => fill(document.createElementNS("http://www.w3.org/2000/svg", tag), props, children);
  const button = (label, className, run) => el("button", { type: "button", class: className || "", on: { click: run } }, label);

  const SHAPES = {
    windows: "M1.5 2.5h13v8.5h-13zM8 11v2.5M5 13.5h6",
    mac: "M3 3h10v7.5H3zM1 13h14",
    linux: "M4.5 1.5h7v13h-7zM6.5 4h3M6.5 6.5h3M8 11.5v.6",
    folder: "M1.5 3.5h4.7l1.6 2h6.7v8h-13z",
    running: "M5 3.5v9l7-4.5z",
    done: "M3 8.5l3.2 3.2L13 4.8",
    failed: "M4 4l8 8M12 4l-8 8",
    stopped: "M4.5 4.5h7v7h-7z",
    paused: "M5.5 3.5v9M10.5 3.5v9",
    again: "M12.6 5.4A5.3 5.3 0 1 0 13.3 9M12.9 2.4v3.3H9.6",
    remove: "M4 4l8 8M12 4l-8 8",
    chevron: "M6 3.5L10.5 8 6 12.5",
  };
  const icon = (shape, className) => svg("svg", { class: `icon ${className || ""}`, viewBox: "0 0 16 16", "aria-hidden": "true" }, svg("path", { d: SHAPES[shape] }));
  const machineIcon = (machine) => icon(/windows/i.test(machine.system) ? "windows" : /mac/i.test(machine.system) ? "mac" : "linux");

  function setText(node, text) {
    if (node.textContent !== text) node.textContent = text;
  }

  /* Rebuild a part of the page only when `key` has changed. */
  function redraw(node, key, make) {
    const text = JSON.stringify(key);
    if (node.drawn === text) return;
    node.drawn = text;
    node.replaceChildren(...[make()].flat().filter(Boolean));
  }

  /* Keep one entry on the page for each item, in the order of the items. `make(item)` returns
   * { node, update(item) }, so a field that is being used stays the same field. */
  function keyed(parent, items, keyOf, make) {
    const before = parent.entries || new Map();
    const keys = new Set(items.map(keyOf));
    for (const [key, { node }] of before) if (!keys.has(key)) node.remove();
    parent.entries = new Map();
    let next = parent.firstElementChild;
    for (const item of items) {
      const key = keyOf(item);
      const entry = before.get(key) || make(item);
      parent.entries.set(key, entry);
      entry.update(item);
      if (entry.node === next) next = next.nextElementSibling;
      else parent.insertBefore(entry.node, next);
    }
  }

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

  // ------------------------------------------------------------------ jobs and computers

  const isActive = (job) => job.state === "running" || job.state === "stopping";
  const isWaiting = (job) => job.state === "waiting";
  const isEnded = (job) => ["done", "failed", "stopped"].includes(job.state);
  const machineOf = (id) => panel.state.machines.find((m) => m.id === id);
  const queueOrder = (a, b) => {
    const levels = Object.keys(PRIORITY);
    return levels.indexOf(a.priority) - levels.indexOf(b.priority) || a.order - b.order;
  };
  /* The plan as it is, or as it would be after a drop where the pointer is. */
  function planOf(job) {
    if (!panel.preview || !panel.preview.jobs[job.id]) return job.machine ? job : null;
    return panel.preview.jobs[job.id].plan;
  }
  const batchOf = (id) => panel.state.batches.find((b) => b.id === id);
  /* The class with the colour of a project. The engine lists projects in the order it met them. */
  function hueOf(project) {
    const place = panel.state.projects.indexOf(project);
    return `hue-${place < HUES ? place : "rest"}`;
  }

  /* Why a computer gets no new jobs, or an empty text. */
  function closedText(machine) {
    if (!machine.online) return `No connection since ${moment(machine.lastSeen)}`;
    if (machine.paused) return "Takes no new jobs";
    return machine.disk < machine.diskKeep ? "Too little free disk" : "";
  }

  // ------------------------------------------------------------------ words

  const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
  const gb = (n) => `${n >= 10 || Number.isInteger(n) ? Math.round(n).toLocaleString("en-US") : n.toFixed(1)} GB`;
  const fileSize = (mb) => (mb < 1 ? `${Math.max(1, Math.round(mb * 1000))} KB` : mb < 9.95 ? `${mb.toFixed(1)} MB` : mb < 999.5 ? `${Math.round(mb)} MB` : `${(mb / 1000).toFixed(1)} GB`);
  const listed = (parts) => parts.filter(Boolean).join(", ");
  const clock = (time) => new Date(time * 1000).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const day = (time) => new Date(time * 1000).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  /* A time, with the date unless it is today. */
  const moment = (time) => (day(time) === day(panel.state.now) ? clock(time) : `${day(time)}, ${clock(time)}`);

  function span(seconds) {
    const minutes = Math.round(seconds / 60);
    if (minutes < 1) return "under 1 min";
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  }

  /* "0.4, 0.6, 0.8 mm" or "0.40 … 1.55 mm · 24 values" for one parameter in several runs. */
  function rangeText(values, word) {
    const all = [...new Set(values)];
    const unit = all[0].slice(all[0].indexOf(" "));
    const short = all[0].includes(" ") && all.every((v) => v.endsWith(unit)) ? all.map((v, i) => (i < all.length - 1 ? v.slice(0, -unit.length) : v)) : all;
    return all.length < 4 ? short.join(", ") : `${short[0]} … ${short[short.length - 1]} · ${plural(all.length, word)}`;
  }

  // ------------------------------------------------------------------ commands

  let toastTimer = 0;

  function toast(message, undo, bad) {
    clearTimeout(toastTimer);
    $("toast").replaceChildren(...(message ? [el("p", { class: bad ? "bad" : "" }, message, undo ? button("Undo", "small", () => send({ action: "undo", number: undo })) : "")] : []));
    toastTimer = setTimeout(() => $("toast").replaceChildren(), undo ? 12000 : 6000);
  }

  async function send(command) {
    const result = await window.runnerFeed.send(command);
    toast(result.message, result.undo, !result.ok);
    panel.draw(); // a field that was refused goes back to the value of the engine
    return result;
  }

  // ------------------------------------------------------------------ notes at the pointer

  function showTip(lines, target) {
    if (panel.moving.length) return;
    const tip = $("tip");
    tip.replaceChildren(...lines.filter(Boolean));
    tip.hidden = false;
    const box = target.getBoundingClientRect();
    const size = tip.getBoundingClientRect();
    const below = box.bottom + 8 + size.height < innerHeight;
    tip.style.left = `${Math.max(8, Math.min(innerWidth - size.width - 8, box.left))}px`;
    tip.style.top = `${below ? box.bottom + 8 : Math.max(8, box.top - size.height - 8)}px`;
  }

  const hideTip = () => { $("tip").hidden = true; };

  /* Put a floating box beside a point, inside the window. */
  function placeNear(box, x, y) {
    const size = box.getBoundingClientRect();
    box.style.left = `${Math.max(8, x + 16 + size.width < innerWidth ? x + 16 : x - size.width - 16)}px`;
    box.style.top = `${Math.max(8, Math.min(innerHeight - size.height - 8, y + 18))}px`;
  }

  // ------------------------------------------------------------------ dragging

  /* One drag at a time, in the schedule or in the list.
   *
   * aim(event) returns what a drop at this point would mean: { command, lane } or null. The engine is
   * asked for the result while the pointer moves, so the plan on the screen is the plan it would really
   * make. With `lane` the job must end up on that computer; it is only fixed there when the engine
   * would choose another one, and where it cannot run a drop does nothing. */
  function drag(event, { title, jobs, aim, move, end }) {
    const from = { x: event.clientX, y: event.clientY };
    const before = new Map(panel.state.jobs.filter(isWaiting).map((j) => [j.id, j]));
    let asked = "";
    let turn = 0;
    let drop = null;
    let moving = false;

    async function ask(target) {
      const mine = ++turn;
      const landed = (r) => r.ok && r.jobs[jobs[0]] && r.jobs[jobs[0]].plan;
      let { command, lane } = target;
      let result = await window.runnerFeed.preview(command);
      if (lane && result.ok && (!landed(result) || landed(result).machine !== lane)) {
        command = Object.assign({}, command, { machine: lane });
        result = await window.runnerFeed.preview(command);
      }
      if (mine !== turn) return;
      const possible = result.ok && (!lane || landed(result));
      drop = possible && result.changed ? command : null;
      panel.preview = possible ? result : null;
      showDrop(title, jobs, before, result, command);
      panel.draw();
    }

    function onMove(e) {
      if (!moving && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 5) return;
      if (!moving) {
        moving = true;
        panel.moving = jobs;
        hideTip();
        document.body.classList.add("dragging");
      }
      e.preventDefault();
      if (move) move(e);
      const target = aim(e);
      const key = JSON.stringify(target);
      if (key !== asked) {
        asked = key;
        if (target) ask(target);
        else cancelPreview();
      }
      placeNear($("drop"), e.clientX, e.clientY);
    }

    function cancelPreview() {
      turn += 1;
      drop = null;
      panel.preview = null;
      $("drop").hidden = true;
      panel.draw();
    }

    async function finish(e) {
      removeEventListener("pointermove", onMove);
      removeEventListener("pointerup", finish);
      removeEventListener("pointercancel", finish);
      removeEventListener("keydown", onKey, true);
      document.body.classList.remove("dragging");
      panel.moving = [];
      const command = e.type === "pointerup" ? drop : null;
      if (moving) {
        // The click that follows a drag must not open the job.
        const swallow = (click) => { click.stopPropagation(); click.preventDefault(); };
        addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => removeEventListener("click", swallow, true), 0);
      }
      if (end) end();
      if (command) await send(command);
      cancelPreview();
    }

    function onKey(e) {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      finish(e);
    }

    addEventListener("pointermove", onMove);
    addEventListener("pointerup", finish);
    addEventListener("pointercancel", finish);
    addEventListener("keydown", onKey, true);
  }

  /* The note at the pointer: where and when it would start, and who has to wait longer. */
  function showDrop(title, jobs, before, result, command) {
    const box = $("drop");
    box.hidden = false;
    const after = result.jobs && result.jobs[jobs[0]];
    const was = before.get(jobs[0]);
    if (!result.ok || !after || !after.plan) {
      box.replaceChildren(el("b", null, title), el("span", { class: "bad" }, result.ok && after ? after.why : result.message));
      return;
    }
    const shift = (id) => (result.jobs[id].plan && before.get(id) && before.get(id).start ? result.jobs[id].plan.start - before.get(id).start : 0);
    const apart = (seconds) => (Math.abs(seconds) < 45 ? "as before" : `${span(Math.abs(seconds))} ${seconds < 0 ? "earlier" : "later"}`);
    const later = Object.keys(result.jobs).filter((id) => !jobs.includes(id) && shift(id) > 45);
    box.replaceChildren(
      el("b", null, title),
      el("span", null, `${machineOf(after.plan.machine).name}, starts ${clock(after.plan.start)}, ${apart(shift(jobs[0]))}`),
      command.cores ? el("span", null, `${plural(command.cores, "core")}, ends ${clock(after.plan.end)}`) : "",
      after.priority !== was.priority ? el("span", null, `Priority becomes ${after.priority}`) : "",
      later.length ? el("span", null, `${plural(later.length, "job")} later, up to ${span(Math.max(...later.map(shift)))}`) : "");
  }

  return Object.assign(panel, {
    $, el, icon, machineIcon, button, setText, redraw, keyed, choice,
    isActive, isWaiting, isEnded, machineOf, queueOrder, planOf, batchOf, hueOf, closedText,
    plural, gb, fileSize, listed, clock, moment, span, rangeText,
    send, showTip, hideTip, drag,
  });
})();
