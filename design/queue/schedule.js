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
    const { duration, ticks, now } = scale;
    const fine = duration < 60;
    $("earlier").disabled = !scale.earlier;
    $("later").disabled = !scale.later;
    $("zoom-in").disabled = duration <= MIN_SECONDS;
    $("zoom-out").disabled = duration >= scale.limit;
    $("compress-idle").setAttribute("aria-pressed", String(view.compressIdle));
    $("live-time").setAttribute("aria-pressed", String(!view.focus));
    $("tracks").classList.toggle("show-now", !scale.later);
    $("next-heading").hidden = !view.showNext;
    setText($("now"), innerWidth < 820 ? "Now" : "Now " + time(now, fine));
    $("now").title = time(now, fine);
    redraw($("axis"), ticks, () => ticks.map(({ left, text, end }) =>
      el("span", { class: end ? "history-end" : "", style: "left:" + left + "px" }, text)));
  }

  function recordedRuns(now) {
    const runs = [];
    for (const job of panel.jobs.values()) {
      if (job.start != null && job.cores && job.machine) {
        runs.push({ job, start: rounded(job.start), end: rounded(job.endedAt ?? job.lastSeen ?? now) });
      }
    }
    // The original ID preserves the order of attempts even if another job has the same start.
    return runs.sort((a, b) => a.start - b.start
      || (a.job.originalId || a.job.id).localeCompare(b.job.originalId || b.job.id));
  }

  function allocate(runs, items) {
    const laneOf = (machine) => ({ ...machine, slots: [], clips: [], next: 0 });
    const lanes = new Map(panel.state.machines.map((machine) => [machine.id, laneOf(machine)]));
    const show = (job) => queue.matches({ ...job, jobs: [job] });
    for (const { job, start, end } of runs) {
      const { machine, cores } = job;
      if (!lanes.has(machine)) lanes.set(machine, laneOf({ id: machine, name: job.machineName, system: job.system, cores: job.machineCores || 0 }));
      const lane = lanes.get(machine);
      const running = isActive(job);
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
      // Crop only after assigning every slot, including those above the new limit.
      const bands = pieces.filter((band) => band.top < (lane.coreLimit ?? Infinity));
      for (const band of bands) if (lane.coreLimit) band.rows = Math.min(band.rows, lane.coreLimit - band.top);
      if (!bands.length) continue;
      const largest = bands.reduce((a, b) => a.rows >= b.rows ? a : b);
      const times = `${time(start, true)} – ${running && !job.lastSeen ? "now" : time(end, true)}`;
      const about = [panel.jobHint(job), job.name, job.project, job.lastSeen ? "Last seen" : job.state, PRIORITY[job.priority], lane.name,
        "Slots " + numbers.join(", "), plural(cores, "core"), times, running && elapsed(start, end)].filter(Boolean).join(" · ");
      if (!show(job)) continue;
      const visible = start === end ? start >= scale.start && start <= scale.end : end > scale.start && start < scale.end;
      if (visible) {
        for (const piece of bands) lane.clips.push({ ...piece, start, end, job, about, kind: "actual" });
      }
      if (running && !job.lastSeen) {
        lane.clips.push({ ...largest, job, about: about + " · " + job.percent + "%", kind: "progress" });
      }
    }
    // Stack the next group from slot one on each computer, before filtering.
    for (const { id, machine, cores } of items) {
      const job = panel.jobs.get(id);
      const lane = lanes.get(machine);
      const top = lane.next;
      const rows = Math.min(cores, lane.coreLimit - top);
      if (rows <= 0) continue;
      lane.next += rows;
      const about = ["Next up", panel.jobHint(job), job.name, PRIORITY[job.priority], lane.name, plural(cores, "core")].join(" · ");
      if (show(job)) lane.clips.push({ top, rows, job, about, kind: "next" });
    }
    for (const lane of lanes.values()) {
      const used = new Set();
      for (const { top, rows } of lane.clips) {
        for (let i = top; i < top + rows; i++) used.add(i);
      }
      lane.numbers = [...used].sort((a, b) => a - b);
      lane.rows = Math.max(1, lane.numbers.length);
      for (const clip of lane.clips) clip.top = lane.numbers.indexOf(clip.top);
    }
    return [...lanes.values()];
  }

  function drawTracks() {
    $("tracks").dataset.next = String(view.showNext);
    const items = view.showNext ? panel.nextUp.values() : [];
    const now = rounded(panel.state.now);
    const runs = recordedRuns(now);
    scale = range(runs, now);
    drawAxis();
    const lanes = allocate(runs, items);
    keyed($("lanes"), lanes, (lane) => lane.id, makeLane);
    queue.sizeLanes(lanes);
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

  function meter(name, sample) {
    const value = sample ? Math.round(sample.percent) + "%" : "—";
    return el("div", { class: "usage " + name.toLowerCase() }, name,
      el("span", null, el("i", { style: "width:" + (sample ? value : "0%") })), el("b", null, value));
  }

  function machineLabel(lane, closed) {
    const offline = lane.online === false;
    const title = el("h3", null, machineIcon(lane), el("span", { title: lane.name }, lane.name));
    if (offline && lane.address) {
      const dot = panel.button("", "offline", () => panel.show("settings", { machine: lane.id }));
      dot.title = lane.name + " · " + closed + ". Open Settings";
      dot.setAttribute("aria-label", dot.title);
      title.append(dot);
    }
    return [title, lane.online && meter("CPU", lane.cpuLoad), lane.online && lane.gpu && meter("GPU", lane.gpuLoad),
      closed && !(offline && lane.address) && el("p", { class: lane.stopping ? "closed" : "closed warn" }, closed)];
  }

  function makeLane() {
    const label = el("div", { class: "lane-name" });
    const slots = el("div", { class: "slots" });
    const grid = el("div", { class: "history-grid" });
    const progress = el("div", { class: "progress-grid" });
    const next = el("div", { class: "next-grid" });
    const bars = el("div");
    const memory = queue.memoryStrip();
    const divider = el("div", { class: "lane-divider", role: "separator", tabIndex: 0,
      "aria-orientation": "horizontal", title: "Drag to resize. Double-click to reset." });
    const plot = el("div", { class: "plot", role: "group" }, grid, progress, next, bars);
    return {
      node: el("div", { class: "lane" }, label, slots, plot, memory.label, memory.strip, divider),
      divider,
      highlightMemory: memory.highlight,
      update(lane) {
        memory.update(lane, scale);
        next.hidden = !view.showNext;
        const closed = lane.online === undefined ? "" : closedText(lane);
        lane.cpuLoad = panel.liveSample(lane.cpuLoad);
        lane.gpuLoad = panel.liveSample(lane.gpuLoad);
        redraw(label, [lane.name, closed, lane.online, lane.cpuLoad?.percent, lane.gpuLoad?.percent],
          () => machineLabel(lane, closed));
        plot.style.setProperty("--count", lane.rows);
        slots.style.setProperty("--count", lane.rows);
        plot.setAttribute("aria-label", "Runs on " + lane.name);
        redraw(grid, [scale.ticks, scale.bands, scale.later], () => [
          ...scale.ticks.filter((tick) => !tick.end).map(({ left }) => el("i", { class: "tick", style: `left:${left}px` })),
          ...scale.bands.map(idleBand),
          scale.later && el("i", { class: "history-break" }),
        ]);
      },
      resize(data, height) {
        const lane = { ...data, core: height / Math.max(1, data.rows), clips: [...data.clips] };
        plot.style.setProperty("--core", lane.core + "px");
        slots.style.setProperty("--core", lane.core + "px");
        redraw(slots, [lane.numbers, lane.core], () => {
          const marks = [];
          for (let i = 0; i + 1 < lane.rows && (lane.rows - i) * lane.core >= 24; i += 4) marks.push(el("span", { style: `--row:${i}` }, String(lane.numbers[i] + 1)));
          if (lane.numbers.length) marks.push(el("span", { class: "last" }, String(lane.numbers.at(-1) + 1)));
          return marks;
        });
        for (const clip of lane.clips) clip.height = clip.rows * lane.core - 1;
        addCallouts(lane);
        keyed(bars, lane.clips, (clip) => clip.job.id + "/" + clip.top + "/" + clip.kind, makeClip);
      },
    };
  }

  function namesOf(job) {
    const id = panel.displayId(job);
    const name = job.batch ? job.own.map(([key, value]) => key === "file" ? value.replace(/\.mph$/, "") : key + " " + value).join(", ") : job.name;
    return [name, id];
  }

  function elapsed(start, end) {
    const seconds = Math.floor(end - start);
    return (seconds < 60 ? seconds + " s" : panel.span(seconds)) + " elapsed";
  }

  // Every piece shows the same ID. The bar itself never grows to fit its label.
  function drawLabel(node, job, kind, width, height) {
    const [name, number] = namesOf(job);
    const unit = number.length * 7.5;
    const full = width >= unit + 65 && height >= 13;
    const rotate = !full && height > width * 1.14;
    const length = rotate ? height : width;
    const depth = rotate ? width : height;
    const size = Math.min(12, depth * 0.87, (length - Math.min(length * 0.08, 6)) * 12 / unit);
    node.classList.toggle("id-only", !full);
    node.classList.toggle("vertical", rotate);
    redraw(node, [name, number, size, job.priority], () => [
      panel.svg("svg", { class: "slot-id", "aria-hidden": "true", viewBox: "0 0 " + unit + " 14",
        width: unit * size / 12, height: size * 1.12, preserveAspectRatio: "none" },
        panel.svg("text", { x: "50%", y: 11, "text-anchor": "middle", textLength: unit - 1,
          lengthAdjust: "spacingAndGlyphs" }, number)),
      el("span", null, name), full && (width > 225 || kind === "next") && el("small", { class: "clip-cores" },
        plural(kind === "next" ? panel.nextUp.get(job.id).cores : job.cores, "core")), kind === "next" && panel.priorityMark(job.priority),
    ]);
  }

  // Find nearby blank space for a legible copy when even a rotated ID is too small.
  function addCallouts(lane) {
    const history = lane.clips.filter((clip) => clip.kind === "actual");
    const used = [];
    for (const clip of history) {
      clip.left = Math.min(scale.x(clip.start), scale.width - 2);
      clip.width = Math.max(2, scale.x(clip.end) - clip.left);
      used.push({ left: clip.left, right: clip.left + clip.width, top: clip.top, bottom: clip.top + clip.rows });
    }
    for (const clip of history) {
      if (clip.width >= 9 && clip.height >= 9) continue;
      const width = panel.displayId(clip.job).length * 7 + 5;
      const rows = 14 / lane.core;
      const top = Math.max(0, Math.min(lane.rows - rows, clip.top + (clip.rows - rows) / 2));
      const overlaps = used.filter((box) => box.top < top + rows && box.bottom > top);
      let before = clip.left - 3;
      let after = clip.left + clip.width + 3;
      for (const box of overlaps.sort((a, b) => b.right - a.right)) {
        if (box.left < before && box.right > before - width) before = box.left - 3;
      }
      for (const box of overlaps.sort((a, b) => a.left - b.left)) {
        if (box.right > after && box.left < after + width) after = box.right + 3;
      }
      const left = after + width > scale.width || (before >= width && clip.left - before < after - clip.left - clip.width)
        ? before - width : after;
      if (left < 0 || left + width > scale.width) continue;
      lane.clips.push({ ...clip, kind: "callout", left, width, top, rows, height: 13 });
      used.push({ left, right: left + width, top, bottom: top + rows });
    }
  }

  function makeClip({ job: { id } }) {
    const node = panel.button("", "clip", () => queue.open(id));
    node.dataset.id = id;
    node.addEventListener("pointerenter", () => queue.light(id));
    node.addEventListener("pointerleave", () => queue.light(null));
    return {
      node,
      update({ job, left, width = Infinity, top, rows, about, height, kind }) {
        const selected = (selection.run || selection.open) === id;
        const state = job.lastSeen ? "last-seen" : isActive(job) ? "running" : job.state;
        node.className = ["clip", hueOf(job), state, kind, job.warning && "warned", selected && "picked", queue.isLit(job) && "lit"].filter(Boolean).join(" ");
        node.style.cssText = `--top:${top};--high:${rows}`;
        node.title = about;
        node.setAttribute("aria-label", about);
        node.setAttribute("aria-pressed", String(selected));
        if (kind === "progress") {
          redraw(node, job.percent, () => el("b", null, job.percent + "%"));
          return;
        }
        if (kind !== "next") {
          node.style.left = left + "px";
          node.style.width = width + "px";
        }
        if (kind === "callout") {
          setText(node, panel.displayId(job));
          return;
        }
        drawLabel(node, job, kind, width, height);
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
