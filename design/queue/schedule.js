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
    const laneOf = (machine) => ({ ...machine, slots: [], ends: [], clips: [], next: 0, booked: 0, waiting: 0 });
    const lanes = new Map(panel.state.machines.map((machine) => [machine.id, laneOf(machine)]));
    const show = (job) => queue.matches({ ...job, jobs: [job] }, queue.timelineFilters);
    for (const { job, start, end } of runs) {
      const { machine, cores } = job;
      if (!lanes.has(machine)) lanes.set(machine, laneOf({ id: machine, name: job.machineName, system: job.system, cores: job.machineCores || 0 }));
      const lane = lanes.get(machine);
      const running = isActive(job);
      if (running) lane.booked += cores;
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
      if (!pieces.some(band => band.top < (lane.coreLimit ?? Infinity))) continue;
      const times = `${time(start, true)} – ${running && !job.lastSeen ? "now" : time(end, true)}`;
      const about = [panel.jobHint(job), job.name, job.project, panel.runtime(job), job.lastSeen ? "Last seen" : job.state, PRIORITY[job.priority], lane.name,
        "Slots " + numbers.join(", "), plural(cores, "core"), times, running && elapsed(start, end)].filter(Boolean).join(" · ");
      if (!show(job)) continue;
      const visible = start === end ? start >= scale.start && start <= scale.end : end > scale.start && start < scale.end;
      const progress = running && !job.lastSeen;
      if (!visible && !progress) continue;
      let top = lane.ends.findIndex(until => until <= start);
      if (top < 0) top = lane.ends.length;
      lane.ends[top] = running ? Infinity : Math.max(start + 0.001, end);
      if (visible) lane.clips.push({ top, rows: 1, start, end, job, about, kind: "actual" });
      if (progress) lane.clips.push({ top, rows: 1, job, about: about + " · " + job.percent + "%", kind: "progress" });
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
      if (show(job)) lane.clips.push({ top: lane.waiting++, rows: 1, job, about, kind: "next" });
    }
    for (const lane of lanes.values()) {
      lane.rows = Math.max(1, lane.ends.length, lane.waiting);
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

  const { gb, windows, readings, meter } = panel;
  const span = (text, className = "") => el("span", { class: className }, text);
  const bold = text => el("b", null, text);

  function miniature(m, data) {
    const { cpu, gpu, ram, disk } = data;
    const closed = closedText(m);
    const pair = (label, value) => span([span(label), bold(value)], "pair");
    const gauge = (label, value, kind, fill, caption, level) => {
      const [text, tone] = panel.pressure[level] || ["—", ""];
      return span([pair(label, value), meter(kind, fill),
        span([caption, span(text, tone)], "pair reading-note")], "mini-gauge " + kind);
    };
    const head = span([machineIcon(m), bold(m.name), span(closed ? "Paused" : "Ready", closed ? "signal warn" : "signal good")], "mini-head");
    if (closed) {
      setText(head.lastChild, !m.online ? "Offline" : m.paused ? "Paused" : m.stopping ? "Stopping" : "Low disk");
    }
    if (!m.online) return [head, span(closed, "notice")];
    const load = sample => !sample ? null : sample.percent >= 90 ? "hold" : "normal";
    const system = panel.liveSample(m.cpuLoad);
    const used = system ? (system.percent * m.cores / 100).toFixed(1) : "—";
    const commit = panel.liveSample(m.commit);
    const usedPercent = (free, total) => total ? 100 * (1 - free / total) + "%" : "—";
    return [head,
      gauge("CPU " + cpu, used + " / " + m.cores + " cores", "cpu", cpu, m.booked + " booked", load(system)),
      gauge("RAM", ram.usage, "ram", ram.percent, "RAM pressure", panel.liveSample(m.ram)?.pressure),
      gauge("Disk free", disk, "disk", usedPercent(m.disk, m.diskTotal), "Disk pressure",
        !m.diskTotal ? null : m.disk < m.diskKeep ? "hold" : "normal"),
      m.gpu && gauge("GPU", gpu, "gpu", gpu, "GPU pressure", load(panel.liveSample(m.gpuLoad))),
      windows(m) && gauge("Commit free", commit ? gb(commit.freeMb / 1024) : "—", "commit",
        usedPercent(commit?.freeMb, commit?.limitMb), "Commit pressure", commit?.pressure)
    ];
  }

  function detail(m, label) {
    const record = m.recording;
    const specs = panel.listed([m.chip, m.cores + " cores", m.gpu?.name, m.system]);
    const title = span([bold(m.name), span("COMSOL " + m.version)], "pair");
    if (!m.online) return [title, span(specs), span(closedText(m), "warn")];
    const fixed = number => Number(number.toFixed(1));
    return [title, span(specs),
      span([span("In use"), span("Jobs"), span("Others"), span("Job limit"),
        span("Cores"), bold(fixed(m.use.cores)), bold(fixed(m.others.cores)), bold(m.coreLimit),
        span("RAM"), bold(gb(m.use.memory)), bold(gb(m.others.memory)), bold(gb(m.memoryLimit))], "breakdown"),
      span([span("Booked by jobs"), bold(m.booked + " / " + m.coreLimit + " cores")], "pair"),
      ...Array.from(label.querySelectorAll(".mini-gauge[hidden] .reading-note"), note => note.cloneNode(true)),
      span([span("Disk free"), bold(gb(m.disk) + " of " + gb(m.diskTotal))], "pair"),
      m.commit && span([span("Commit free"), bold(gb(m.commit.freeMb / 1024) + " of " + gb(m.commit.limitMb / 1024))], "pair"),
      span([span("Memory recording"), bold(record.enabled ? "Every " + record.interval + " s" : "Paused")], "pair")
    ];
  }

  function makeLane({ id }) {
    const label = panel.button("", "lane-name mini", () => panel.show("settings", { machine: id }));
    const tip = el("span", { class: "machine-tip", role: "tooltip", id: "tip-" + id });
    label.setAttribute("aria-describedby", tip.id);
    let current;
    const describe = () => redraw(tip, [label.drawn, label.dataset.visible, current.memoryLimit, current.use, current.others, current.recording],
      () => detail(current, label));
    label.onkeydown = e => { if (e.key === "Escape") tip.hidden = true; };
    label.onpointerenter = label.onfocus = () => {
      tip.hidden = false;
      if (current.online !== undefined) describe();
    };
    const grid = el("div", { class: "history-grid" });
    const progress = el("div", { class: "progress-grid" });
    const next = el("div", { class: "next-grid" });
    const bars = el("div");
    const memory = queue.memoryStrip();
    const divider = el("div", { class: "lane-divider", role: "separator", tabIndex: 0,
      "aria-orientation": "horizontal", title: "Drag to resize this computer. Hold Shift to resize together. Double-click to reset." });
    const plot = el("div", { class: "plot", role: "group" }, grid, progress, next, bars);
    return {
      node: el("div", { class: "lane" }, label, tip, plot, memory.label, memory.strip, divider),
      divider,
      highlightMemory: memory.highlight,
      update(lane) {
        memory.update(lane, scale);
        next.hidden = !view.showNext;
        current = lane;
        label.disabled = lane.online === undefined;
        label.setAttribute("aria-label", label.disabled ? lane.name : "Open " + lane.name + " settings");
        if (label.disabled) {
          tip.hidden = true;
          redraw(label, [lane.name], () => span([machineIcon(lane), bold(lane.name)], "mini-head"));
        } else {
          const data = readings(lane);
          redraw(label, [lane.name, lane.online, closedText(lane), lane.booked, lane.coreLimit, lane.cores,
            data, panel.liveSample(lane.cpuLoad)?.percent, panel.liveSample(lane.gpuLoad)?.percent,
            lane.disk, lane.diskTotal, lane.diskKeep, panel.liveSample(lane.commit)?.pressure],
            () => miniature(lane, data));
        }
        plot.style.setProperty("--count", lane.rows);
        plot.setAttribute("aria-label", "Runs on " + lane.name);
        redraw(grid, [scale.ticks, scale.bands, scale.later], () => [
          ...scale.ticks.filter((tick) => !tick.end).map(({ left }) => el("i", { class: "tick", style: `left:${left}px` })),
          ...scale.bands.map(idleBand),
          scale.later && el("i", { class: "history-break" }),
        ]);
      },
      resize(data, height) {
        const visible = Math.floor((height - 18) / 41);
        label.dataset.visible = visible;
        label.querySelectorAll(".mini-gauge").forEach((field, index) => { field.hidden = index >= visible; });
        if (!label.disabled && label.matches(":hover, :focus-visible")) describe();
        const lane = { ...data, core: height / Math.max(1, data.rows), clips: [...data.clips] };
        plot.style.setProperty("--core", lane.core + "px");
        for (const clip of lane.clips) clip.height = clip.rows * lane.core - 1;
        for (const clip of lane.clips) {
          if (clip.kind !== "actual") continue;
          clip.width = Math.max(2, Math.round(scale.x(clip.end) - scale.x(clip.start)));
          clip.left = Math.max(0, Math.min(Math.round(scale.x(clip.start)), scale.width - clip.width));
        }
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

  function fitLabel(number, width, height) {
    const unit = number.length * 7.5;
    const full = width >= unit + 74 && height >= 15;
    const rotate = !full && width < unit + 4 && height > width;
    const length = rotate ? height : width;
    const depth = rotate ? width : height;
    const size = Math.min(13, Math.floor((depth - 2) / 1.12), Math.floor((length - 4) * 12 / unit));
    return { unit, full, rotate, size };
  }

  function drawLabel(node, job, kind, width, height) {
    const [name, number] = namesOf(job);
    const { unit, full, rotate, size } = fitLabel(number, width, height);
    node.classList.toggle("id-only", !full);
    node.classList.toggle("vertical", rotate);
    redraw(node, [name, number, size, job.priority, job.cores, full, width > 225], () => [
      size >= 11 && panel.svg("svg", { class: "slot-id", "aria-hidden": "true", viewBox: "0 0 " + unit + " 14",
        width: unit * size / 12, height: size * 1.12, preserveAspectRatio: "none" },
        panel.svg("text", { x: "50%", y: 11, "text-anchor": "middle", textLength: unit - 1,
          lengthAdjust: "spacingAndGlyphs" }, number)),
      el("span", null, name), full && (width > 225 || kind === "next") && el("small", { class: "clip-cores" },
        plural(kind === "next" ? panel.nextUp.get(job.id).cores : job.cores, "core")), kind === "next" && panel.priorityMark(job.priority),
    ]);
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
