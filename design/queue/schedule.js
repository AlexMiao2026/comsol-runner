/* A shared history axis, current progress and one group of waiting jobs. */
(function () {
  "use strict";

  const { $, el, keyed, redraw, setText, machineIcon, closedText, isActive, day, plural } = panel;
  const queue = panel.page("queue");
  const { hueOf, PRIORITY, timeline: view } = panel;
  const { selection, rounded, range, time, MIN_SECONDS } = queue;
  let scale;

  $("tracks").title = "Scroll anywhere on the timeline to zoom. Hold Shift to scroll instead.";
  $("axis").title = "Click to focus on a time. Scroll to zoom in or out.";
  $("compress-idle").title = "Shorten idle time to thin bands where no computer was running a job.";

  function drawAxis() {
    const { start, end, duration, ticks, now } = scale;
    const fine = duration < 60;
    const stamp = (t) => day(t) + " " + time(t, fine);
    const rangeText = stamp(start) + " – " + (day(start) === day(end) ? time(end, fine) : stamp(end));
    const shortRange = panel.clock(start) + " – " + panel.clock(end);
    redraw($("time-range"), [rangeText, shortRange], () => [el("span", null, rangeText), el("span", null, shortRange)]);
    $("time-range").title = rangeText;
    $("earlier").disabled = !scale.earlier;
    $("later").disabled = !scale.later;
    $("zoom-in").disabled = duration <= MIN_SECONDS;
    $("zoom-out").disabled = duration >= scale.limit;
    $("compress-idle").setAttribute("aria-pressed", String(view.compressIdle));
    $("live-time").setAttribute("aria-pressed", String(!view.focus));
    $("tracks").classList.toggle("show-now", !scale.later);
    $("next-heading").hidden = !view.showNext;
    setText($("now"), "Now " + time(now, fine));
    redraw($("axis"), ticks, () => ticks.map(({ left, text, end }) =>
      el("span", { class: end ? "history-end" : "", style: "left:" + left + "px" }, text)));
  }

  function recordedRuns(now) {
    const runs = [];
    for (const job of panel.jobs.values()) {
      if (job.start != null && job.cores && job.machine) {
        runs.push({ job, start: rounded(job.start), end: rounded(job.endedAt ?? now) });
      }
    }
    // The original ID preserves the order of attempts even if another job has the same start.
    return runs.sort((a, b) => a.start - b.start
      || (a.job.originalId || a.job.id).localeCompare(b.job.originalId || b.job.id));
  }

  function allocate(runs, items) {
    const laneOf = (machine) => ({ ...machine, busy: 0, slots: [], clips: [], next: 0, minCore: 4 });
    const lanes = new Map(panel.state.machines.map((machine) => [machine.id, laneOf(machine)]));
    const show = (job) => queue.matches({ ...job, jobs: [job] });
    for (const { job, start, end } of runs) {
      const { machine, cores } = job;
      if (!lanes.has(machine)) lanes.set(machine, laneOf({ id: machine, name: job.machineName, system: job.system, cores: job.machineCores || 0 }));
      const lane = lanes.get(machine);
      const running = isActive(job);
      if (running) lane.busy += cores;
      const pieces = [];
      for (let i = 0, used = 0; used < cores; i++) {
        if (lane.slots[i] > start) continue;
        // Even an attempt that started this millisecond holds its slots.
        lane.slots[i] = running ? Infinity : end;
        used++;
        const prev = pieces.at(-1);
        if (prev && prev.top + prev.rows === i) prev.rows++;
        else pieces.push({ top: i, rows: 1 });
      }
      const numbers = pieces.map(({ top, rows }) => rows > 1 ? `${top + 1}–${top + rows}` : top + 1);
      const largest = pieces.reduce((a, b) => a.rows >= b.rows ? a : b);
      if (running) lane.minCore = Math.max(lane.minCore, 17 / largest.rows);
      const times = `${time(start, true)} – ${running ? "now" : time(end, true)}`;
      const about = [job.label || job.id, job.name, job.state, PRIORITY[job.priority], lane.name,
        "Slots " + numbers.join(", "), plural(cores, "core"), times, running && elapsed(start)].filter(Boolean).join(" · ");
      if (!show(job)) continue;
      const visible = start === end ? start >= scale.start && start <= scale.end : end > scale.start && start < scale.end;
      if (visible) {
        for (const piece of pieces) lane.clips.push({ ...piece, start, end, job, about, cores, kind: "actual" });
      }
      if (running) {
        lane.clips.push({ ...largest, job, about: about + " · " + job.percent + "%", kind: "progress" });
      }
    }
    // Stack the next group from slot one on each computer, before filtering.
    for (const { id, machine, cores } of items) {
      const job = panel.jobs.get(id);
      const lane = lanes.get(machine);
      const top = lane.next;
      lane.next += cores;
      lane.minCore = Math.max(lane.minCore, 17 / cores);
      const about = ["Next up", id, job.name, PRIORITY[job.priority], lane.name, plural(cores, "core")].join(" · ");
      if (show(job)) lane.clips.push({ top, rows: cores, job, about, cores, kind: "next" });
    }
    return [...lanes.values()].map((lane) => ({ ...lane, rows: Math.max(lane.cores, lane.slots.length, lane.next) }));
  }

  function drawTracks() {
    $("tracks").dataset.next = String(view.showNext);
    const items = view.showNext ? panel.nextUp.values() : [];
    const now = rounded(panel.state.now);
    const runs = recordedRuns(now);
    scale = range(runs, now);
    drawAxis();
    const lanes = allocate(runs, items);
    const total = lanes.reduce((n, lane) => n + lane.rows, 0);
    const core = Math.min(10, innerHeight * 0.21 / Math.max(1, total));
    for (const lane of lanes) lane.core = Math.max(core, lane.minCore, 28 / Math.max(1, lane.rows));
    keyed($("lanes"), lanes, (lane) => lane.id, makeLane);
  }

  function idleBand({ left, right, start, end, length }) {
    const minutes = Math.floor(length / 60);
    const hours = Math.floor(minutes / 60);
    const duration = length < 1 ? Math.round(length * 1000) + " ms" : !minutes ? length + " s"
      : (hours ? hours + " h " : "") + minutes % 60 + " min " + Math.floor(length % 60) + " s";
    const label = duration.replace(/ 0 s$/, "");
    const stamp = (t) => day(t) + " " + time(t, length < 60);
    return el("div", { class: "idle-band", style: `left:${left}px;width:${right - left}px`,
      title: `All computers idle for ${duration} · ${stamp(start)} – ${stamp(end)}` }, el("span", null, "// " + label), el("span", null, "//"));
  }

  function makeLane() {
    const label = el("div", { class: "lane-name" });
    const slots = el("div", { class: "slots" });
    const grid = el("div", { class: "history-grid" });
    const progress = el("div", { class: "progress-grid" });
    const next = el("div", { class: "next-grid" });
    const bars = el("div");
    const memory = queue.memoryStrip();
    const plot = el("div", { class: "plot", role: "group" }, grid, progress, next, bars);
    return {
      node: el("div", { class: "lane" }, label, slots, plot, memory.label, memory.strip),
      highlightMemory: memory.highlight,
      update(lane) {
        memory.update(lane, scale);
        next.hidden = !view.showNext;
        const closed = lane.online === undefined ? "" : closedText(lane);
        redraw(label, [lane.name, lane.rows, lane.busy, closed, lane.online, lane.stopping], () => [
          el("h3", null, machineIcon(lane), lane.name),
          el("small", null, `${lane.busy} / ${lane.rows} slots in use`),
          closed ? el("p", { class: lane.helperStopped || lane.stopping ? "closed" : "closed warn" }, closed) : "",
          panel.helperControl(lane),
        ]);
        plot.style.setProperty("--core", lane.core + "px");
        slots.style.setProperty("--core", lane.core + "px");
        plot.style.setProperty("--count", lane.rows);
        slots.style.setProperty("--count", lane.rows);
        plot.setAttribute("aria-label", "Runs on " + lane.name);
        redraw(slots, [lane.rows, lane.core], () => {
          const marks = [];
          for (let i = 0; (lane.rows - i) * lane.core >= 24; i += 4) marks.push(el("span", { style: `--row:${i}` }, String(i + 1)));
          marks.push(el("span", { class: "last" }, String(lane.rows)));
          return marks;
        });
        redraw(grid, [scale.ticks, scale.bands, scale.later], () => [
          ...scale.ticks.filter((tick) => !tick.end).map(({ left }) => el("i", { class: "tick", style: `left:${left}px` })),
          ...scale.bands.map(idleBand),
          scale.later && el("i", { class: "history-break" }),
        ]);
        setText(progress, lane.clips.some((clip) => clip.kind === "progress") ? "" : "—");
        setText(next, lane.clips.some((clip) => clip.kind === "next") ? "" : "No jobs to show");
        keyed(bars, lane.clips, (clip) => clip.job.id + "/" + clip.top + "/" + clip.kind, makeClip);
      },
    };
  }

  function namesOf(job) {
    const id = job.originalId || job.id;
    const name = job.batch ? job.own.map(([key, value]) => key === "file" ? value.replace(/\.mph$/, "") : key + " " + value).join(", ") : job.name;
    return [name, id];
  }

  function elapsed(start) {
    const seconds = Math.floor(scale.now - start);
    return (seconds < 60 ? seconds + " s" : panel.span(seconds)) + " elapsed";
  }

  function labels(job, kind, cores, width) {
    const [name, number] = namesOf(job);
    const priority = PRIORITY[job.priority];
    const count = plural(cores, "core");
    const part = isActive(job) ? elapsed(job.start) : job.state;
    const subtitle = kind === "next" ? priority + " · " + count
      : [part, width >= 150 && priority, width >= 205 && count].filter(Boolean).join(" · ");
    return [number + " · " + name, number, name, subtitle];
  }

  function makeClip({ job: { id } }) {
    const node = panel.button("", "clip", () => queue.open(id));
    node.dataset.id = id;
    node.addEventListener("pointerenter", () => queue.light(id));
    node.addEventListener("pointerleave", () => queue.light(null));
    return {
      node,
      update({ job, start, end, top, rows, about, cores, kind }) {
        const selected = (selection.run || selection.open) === id;
        const state = isActive(job) ? "running" : job.state;
        node.className = ["clip", hueOf(job), state, kind, job.warning && "warned", selected && "picked", queue.isLit(job) && "lit"].filter(Boolean).join(" ");
        node.style.cssText = `--top:${top};--high:${rows}`;
        node.title = about;
        node.setAttribute("aria-label", about);
        node.setAttribute("aria-pressed", String(selected));
        if (kind === "progress") {
          setText(node, job.percent + "%");
          return;
        }
        let width;
        if (kind === "actual") {
          const left = scale.x(start);
          width = scale.x(end) - left;
          node.style.left = Math.min(left, scale.width - 2) + "px";
          node.style.width = Math.max(2, width) + "px";
        }
        const [title, number, short, subtitle] = labels(job, kind, cores, width);
        redraw(node, [title, number, short, subtitle, job.priority], () => [
          el("b", null, title), el("strong", null, number), el("em", null, short), el("small", null, subtitle),
          kind === "next" && panel.priorityMark(job.priority),
        ]);
      },
    };
  }

  function pan(direction) {
    view.focus = { time: scale.at((1 + direction) / 2), at: 0.5 };
    panel.draw();
  }

  function position(event) {
    const left = $("axis").getBoundingClientRect().left;
    return (event.clientX - left) / scale.width;
  }

  function zoomBy(factor, at) {
    const { duration, fit, limit } = scale;
    if (factor < 1 ? duration <= MIN_SECONDS : duration >= limit) return;
    const target = Math.max(MIN_SECONDS, rounded(duration * factor));
    const next = factor > 1 && target + 0.001 >= limit ? limit : Math.min(limit, target);
    if (next === duration) return;
    const all = factor > 1 && next === fit && fit === limit;
    if (all) {
      view.focus = null;
      view.preset = 0;
    } else if (view.focus || (at !== undefined && at !== 1)) view.focus = { time: scale.at(at ?? 0.5), at: at ?? 0.5 };
    view.minutes = all ? 0 : next / 60;
    panel.draw();
  }

  $("zoom-out").addEventListener("click", () => zoomBy(2));
  $("zoom-in").addEventListener("click", () => zoomBy(0.5));
  $("earlier").addEventListener("click", () => pan(-1));
  $("later").addEventListener("click", () => pan(1));
  $("live-time").addEventListener("click", () => { view.focus = null; panel.draw(); });
  $("compress-idle").addEventListener("click", () => panel.changeTimeline({ compressIdle: !view.compressIdle }));
  $("axis").addEventListener("click", (event) => {
    const at = event.detail || event.clientX ? position(event) : 0.5;
    if (at < 0 || at > 1 || scale.duration <= MIN_SECONDS) return;
    view.focus = { time: scale.at(at), at: 0.5 };
    view.minutes = Math.max(MIN_SECONDS, rounded(scale.duration / 4)) / 60;
    panel.draw();
  });
  // Chromium reports a pinch as a pixel wheel event with a synthetic Control modifier.
  let controlDown = false;
  window.addEventListener("keydown", (event) => { controlDown = event.ctrlKey; });
  window.addEventListener("keyup", (event) => { controlDown = event.ctrlKey; });
  window.addEventListener("blur", () => { controlDown = false; });
  let pixels = 0;
  let last = 0;
  $("tracks").addEventListener("wheel", (event) => {
    if (!event.deltaY || event.shiftKey || event.altKey || event.metaKey) return;
    const pixelWheel = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL;
    if (event.ctrlKey && (controlDown || !pixelWheel)) return;
    event.preventDefault();
    if (event.timeStamp - last > 180 || pixels * event.deltaY < 0) pixels = 0;
    last = event.timeStamp;
    pixels += event.deltaY;
    if (pixelWheel && Math.abs(pixels) < (event.ctrlKey ? 15 : 60)) return;
    pixels = 0;
    zoomBy(event.deltaY < 0 ? 0.5 : 2, Math.max(0, Math.min(1, position(event))));
  }, { passive: false });
  queue.drawTracks = drawTracks;
})();
