/* Started runs share one clock. Allocate before filtering, so zoom and search never move a run. */
(function () {
  "use strict";

  const { $, el, keyed, redraw, setText, machineIcon, closedText, isActive, day, plural } = panel;
  const queue = panel.page("queue");
  const { view, hueOf, PRIORITY } = queue;
  const CORES = [1, 2, 4, 8, 12, 16, 24, 32, 48, 64];
  const clock = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });
  function time(t, fine = false) {
    const ms = Math.round(t * 1000);
    return clock.format(ms) + (fine ? "." + String(ms % 1000).padStart(3, "0") : "");
  }
  const zoom = [...$("zoom").children];
  const MIN_SECONDS = 0.01;
  let scale;
  let center = null;
  let preset = view.minutes * 60;

  function range(jobs) {
    const now = Math.round(panel.state.now * 1000) / 1000;
    const first = jobs.length ? Math.min(...jobs.map((j) => j.start)) : now;
    const last = jobs.length ? Math.max(...jobs.map((j) => j.endedAt ?? now)) : now;
    const fit = Math.max(MIN_SECONDS, Math.round((last - first) * 1000) / 1000);
    const duration = view.minutes ? Math.round(view.minutes * 60000) / 1000 : fit;
    const end = center === null ? last : Math.min(last, Math.max(first + duration, center + duration / 2));
    const start = end - duration;
    const width = $("axis").clientWidth;
    const x = (t) => width * (t - start) / duration;
    const step = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400, 43200]
      .find((n) => n * width >= duration * 110) || Math.ceil(duration / 4);
    const ticks = [];
    for (let t = Math.ceil(start / step) * step; t < end; t += step) {
      const left = x(t);
      if (left > 48 && left < width - 54) ticks.push({ left, text: time(t, step < 1) });
    }
    return { first, last, start, end, x, width, fit, duration, ticks, live: jobs.some(isActive) && end === now };
  }

  function drawAxis() {
    const { start, end, duration, ticks, live } = scale;
    const stamp = (t) => day(t) + " " + time(t, duration < 60);
    setText($("time-range"), stamp(start) + " – " + (day(start) === day(end) ? time(end, duration < 60) : stamp(end)));
    $("earlier").disabled = !view.minutes || start <= scale.first;
    $("later").disabled = end >= scale.last;
    $("zoom-in").disabled = duration <= MIN_SECONDS;
    $("zoom-out").disabled = duration >= Math.max(preset, scale.fit);
    for (const node of zoom) node.setAttribute("aria-pressed", String(Number(node.value) === view.minutes));
    redraw($("axis"), [ticks, live], () => [
      ...ticks.map(({ left, text }) => el("span", { style: `left:${left}px` }, text)),
      live ? el("b", null, "Now") : "",
    ]);
    $("axis").title = "Click to focus on a time. Scroll to zoom in or out.";
  }

  // Adjacent free slots form a single piece. A run can use more than one piece.
  function allocate(jobs) {
    const lanes = new Map(panel.state.machines.map((machine) => [machine.id, { ...machine, slots: [], clips: [] }]));
    // The attempt keeps its original tie-breaker when the waiting job reuses its ID.
    jobs.sort((a, b) => a.start - b.start || (a.originalId || a.id).localeCompare(b.originalId || b.id));
    let detail = "";
    for (const job of jobs) {
      const { machine, start } = job;
      if (!lanes.has(machine)) lanes.set(machine, { id: machine, name: job.machineName, system: job.system, cores: job.machineCores || 0, slots: [], clips: [] });
      const lane = lanes.get(machine);
      const slots = lane.slots;
      const end = job.endedAt ?? panel.state.now;
      const pieces = [];
      for (let i = 0, used = 0; used < job.cores; i++) {
        if (slots[i] > start) continue;
        slots[i] = job.endedAt ?? Infinity;
        used++;
        const prev = pieces.at(-1);
        if (prev && prev.top + prev.rows === i) prev.rows++;
        else pieces.push({ top: i, rows: 1 });
      }
      const numbers = pieces.map(({ top, rows }) => rows > 1 ? `${top + 1}–${top + rows}` : top + 1);
      const about = [job.label || job.id, job.name, job.state, PRIORITY[job.priority], lane.name,
        "Slots " + numbers.join(", "), plural(job.cores, "core"), time(start, true) + " – " + (job.endedAt ? time(end, true) : "now")].filter(Boolean).join(" · ");
      if (view.open === job.id) detail = about;
      if (!queue.matches({ ...job, jobs: [job] }) || end < scale.start || start > scale.end) continue;
      for (const piece of pieces) lane.clips.push({ ...piece, start, end, job, about });
    }
    setText($("run-detail"), detail);
    return [...lanes.values()].map((lane) => ({ ...lane, rows: Math.max(lane.cores, lane.slots.length) }));
  }

  function drawTracks() {
    const jobs = [...queue.jobs.values()].filter((job) => job.start != null && job.cores && job.machine);
    scale = range(jobs);
    drawAxis();
    const lanes = allocate(jobs);
    const total = lanes.reduce((n, lane) => n + lane.rows, 0);
    const core = Math.max(4, Math.min(10, innerHeight * 0.29 / Math.max(1, total)));
    $("tracks").style.setProperty("--core", core + "px");
    keyed($("lanes"), lanes, (lane) => lane.id, makeLane);
  }

  function makeLane() {
    const label = el("div", { class: "lane-name" });
    const slots = el("div", { class: "slots" });
    const grid = el("div");
    const bars = el("div");
    const plot = el("div", { class: "plot", role: "group" }, grid, bars);
    return {
      node: el("div", { class: "lane" }, label, slots, plot),
      update(lane) {
        const closed = lane.online === undefined ? "" : closedText(lane);
        const busy = lane.slots.filter((end) => end === Infinity).length;
        redraw(label, [lane.name, lane.rows, busy, closed], () => [
          el("h3", null, machineIcon(lane), lane.name),
          el("small", null, `${busy} / ${lane.rows} slots in use`),
          closed ? el("p", { class: "closed" }, closed) : "",
        ]);
        plot.style.setProperty("--count", lane.rows);
        plot.setAttribute("aria-label", "Runs on " + lane.name);
        redraw(slots, lane.rows, () => {
          const marks = [];
          for (let i = 0; i + 4 < lane.rows; i += 4) marks.push(el("span", { style: `--row:${i}` }, String(i + 1)));
          marks.push(el("span", { class: "last" }, String(lane.rows)));
          return marks;
        });
        redraw(grid, [scale.ticks, scale.live], () => [
          ...scale.ticks.map(({ left }) => el("i", { class: "tick", style: `left:${left}px` })),
          scale.live ? el("i", { class: "now" }) : "",
        ]);
        keyed(bars, lane.clips, (clip) => clip.job.id + "/" + clip.top, makeClip);
      },
    };
  }

  /* Texts for a clip from long to short. A run of a batch is named by what is different in it. */
  function namesOf(job) {
    if (isActive(job) && job.priority === "cutoff") return [`${job.id} · Cutoff · ${job.name}`, job.id + " · Cutoff", job.id];
    if (job.archive) return [job.label + " · " + job.name, job.label, job.originalId];
    if (job.batch) {
      const values = job.own.map(([, value]) => value.replace(/\.mph$/, ""));
      const full = job.own.map(([name], i) => (name === "file" ? values[i] : `${name} ${values[i]}`));
      const short = job.own.map(([name], i) => (name === "file" && /\d+$/.test(values[i]) ? values[i].match(/\d+$/)[0] : values[i].split(" ")[0]));
      return [full.join(", "), job.id + " · " + short.join(", "), job.id];
    }
    const words = job.name.split(" ");
    return [job.name, job.name.split(",")[0], ...words.slice(1).map((_, i) => `${words.slice(0, words.length - 1 - i).join(" ").replace(/,$/, "")}…`), job.originalId || job.id];
  }

  function makeClip({ job: { id } }) {
    const node = panel.button("", "clip", () => queue.open(id));
    node.addEventListener("pointerenter", () => queue.light(id));
    node.addEventListener("pointerleave", () => queue.light(null));
    return {
      node,
      update({ job, start, end, top, rows, about }) {
        const left = Math.max(0, scale.x(start));
        const width = Math.max(2, Math.min(scale.width, scale.x(end)) - left - 1);
        const state = isActive(job) ? "running" : job.state;
        node.className = ["clip", hueOf(job), state, job.warning && "warned", view.open === id && "picked", queue.isLit(job) && "lit"].filter(Boolean).join(" ");
        node.style.cssText = `left:${Math.min(left, scale.width - width)}px;width:${width}px;--top:${top};--high:${rows}`;
        node.title = about;
        node.setAttribute("aria-label", about);
        node.setAttribute("aria-pressed", String(view.open === id));
        const text = namesOf(job).find((name) => name.length * 7 + 14 < width);
        const more = [PRIORITY[job.priority], plural(job.cores, "core"), isActive(job) ? job.percent + "%" : job.state].filter(Boolean).join(" · ");
        const brief = PRIORITY[job.priority] + " · " + job.percent + "%";
        const subtitle = isActive(job) && job.priority === "cutoff"
          ? plural(job.cores, "core") + " · " + job.percent + "%"
          : isActive(job) && width < 160 ? brief : more;
        redraw(node, [text, subtitle], () => text ? [el("b", null, text), el("small", null, subtitle)] : []);
      },
    };
  }

  function pan(direction) {
    center = (scale.start + scale.end + direction * scale.duration) / 2;
    panel.draw();
  }

  function position(event) {
    const left = $("axis").getBoundingClientRect().left;
    return Math.max(0, Math.min(1, (event.clientX - left) / scale.width));
  }

  function zoomBy(factor, at) {
    const { duration, start, fit } = scale;
    const limit = Math.max(fit, preset);
    const next = Math.min(limit, Math.max(MIN_SECONDS, Math.round(duration * factor * 1000) / 1000));
    if (next === duration) return;
    // The buttons follow a live clock. The wheel keeps the pointer's time fixed.
    const all = factor > 1 && next === fit && fit >= preset;
    if (all) center = null;
    else if (at !== undefined || center !== null) center = start + duration / 2 + ((at ?? 0.5) - 0.5) * (duration - next);
    view.minutes = all ? 0 : next / 60;
    panel.draw();
  }

  for (const node of zoom) node.addEventListener("click", () => {
    view.minutes = Number(node.value);
    preset = view.minutes * 60;
    center = null;
    panel.draw();
  });
  $("zoom-out").addEventListener("click", () => zoomBy(2));
  $("zoom-in").addEventListener("click", () => zoomBy(0.5));
  $("earlier").addEventListener("click", () => pan(-1));
  $("later").addEventListener("click", () => pan(1));
  $("live-time").addEventListener("click", () => { center = null; panel.draw(); });
  $("axis").addEventListener("click", (event) => {
    const at = event.detail ? position(event) : 0.5;
    center = scale.start + at * scale.duration;
    view.minutes = Math.max(MIN_SECONDS, Math.floor(scale.duration * 1000 / 4) / 1000) / 60;
    panel.draw();
  });
  $("axis").addEventListener("wheel", (event) => {
    if (!event.deltaY || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    zoomBy(event.deltaY < 0 ? 0.5 : 2, position(event));
  }, { passive: false });
  Object.assign(queue, { CORES, drawTracks, namesOf });
})();
