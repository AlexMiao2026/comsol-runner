/* Schedule: every computer is a track, every run a clip on it. Width is time, height is the number of
 * cores, so runs that go on at the same time lie above each other. A waiting run can be dragged to
 * another place or computer, and its lower edge changes its number of cores. */
(function () {
  "use strict";

  const { $, el, setText, redraw, keyed, icon, machineIcon, view, isActive, isWaiting, isEnded, machineOf, planOf, batchOf, hueOf, closedText, plural, clock, listed, span } = panel;
  const CORES = [1, 2, 4, 8, 12, 16, 24, 32, 48, 64];
  const PAST_SHARE = 0.24;
  /* Minutes that the time axis can show, and minutes between its marks. */
  const SPANS = [30, 40, 50, 60, 75, 90, 105, 120, 150, 180, 210, 240, 300, 360, 420, 480, 600, 720, 960, 1200, 1440, 2160, 2880, 4320, 5760, 8640, 11520];
  const TICKS = [2, 5, 10, 15, 20, 30, 60, 120, 180, 360, 720, 1440];

  const rowsOf = new Map(); // first row of runs that have started, so they stay where they are
  const pen = document.createElement("canvas").getContext("2d");
  pen.font = `600 12.5px ${getComputedStyle(document.body).fontFamily}`;
  /* The widest line of a text. Digits are all as wide as a 0 here. */
  const widthOf = (text) => Math.max(...text.split("\n").map((line) => pen.measureText(line.replace(/\d/g, "0")).width));
  let scale = null;
  let core = 9; // height of one core in px

  // ------------------------------------------------------------------ time axis

  function minutesShown() {
    if (view.minutes) return view.minutes / (1 - PAST_SHARE);
    const ahead = (Math.max(panel.state.now, ...panel.state.jobs.filter((j) => !isEnded(j)).map((j) => j.end || 0)) - panel.state.now) / 60;
    return SPANS.find((minutes) => ahead <= minutes * (1 - PAST_SHARE)) || SPANS[SPANS.length - 1];
  }

  function drawTracks() {
    const { now, machines, jobs } = panel.state;
    const seconds = minutesShown() * 60;
    const width = $("axis").clientWidth;
    const from = now - seconds * PAST_SHARE;
    scale = { from, seconds, width, x: (time) => ((time - from) / seconds) * width };

    const every = 60 * (TICKS.find((minutes) => (minutes * 60 / seconds) * width >= 76) || TICKS[TICKS.length - 1]);
    const midnight = new Date(from * 1000).setHours(0, 0, 0, 0) / 1000;
    const ticks = [];
    for (let t = midnight + Math.ceil((from - midnight) / every) * every; t < from + seconds; t += every) ticks.push(t);
    $("axis").replaceChildren(
      ...ticks.filter((t) => Math.abs(scale.x(t) - scale.x(now)) > 48 && scale.x(t) > 18 && scale.x(t) < width - 18)
        .map((t) => el("span", { class: t < now ? "gone" : "", style: `left:${scale.x(t)}px` }, clock(t))),
      el("b", { style: `left:${scale.x(now)}px` }, clock(now)));
    $("tracks").classList.toggle("paused", panel.state.paused);

    const rows = machines.map((m) => Math.max(m.coreLimit, jobs.filter((j) => isActive(j) && j.machine === m.id).reduce((sum, j) => sum + j.cores, 0)));
    core = Math.max(5, Math.min(10, (innerHeight * 0.36) / rows.reduce((sum, n) => sum + n, 0)));
    keyed($("lanes"), machines.map((machine, i) => ({ machine, rows: rows[i], ticks })), ({ machine }) => machine.id, makeLane);
  }

  // ------------------------------------------------------------------ one computer

  function makeLane({ machine: { id } }) {
    const head = el("h3");
    const closed = el("p", { class: "closed" });
    const grid = el("div");
    const clips = el("div");
    const empty = el("p", { class: "nothing" }, "Nothing planned here");
    const plot = el("div", { class: "plot", role: "group" }, grid, clips, empty);
    return {
      node: el("div", { class: "lane", "data-machine": id }, el("div", { class: "lane-name" }, head, closed), plot),
      plot,
      update({ machine, rows, ticks }) {
        redraw(head, [machine.name, machine.system], () => [machineIcon(machine), machine.name]);
        setText(closed, closedText(machine));
        plot.setAttribute("aria-label", `Runs on ${machine.name}`);
        plot.style.height = `${rows * core}px`;
        plot.style.setProperty("--four", `${4 * core}px`);
        const nowAt = scale.x(panel.state.now);
        grid.replaceChildren(el("i", { class: "gone", style: `width:${nowAt}px` }), ...ticks.map((t) => el("i", { class: "tick", style: `left:${scale.x(t)}px` })), el("i", { class: "now", style: `left:${nowAt}px` }));
        const shown = clipsOn(machine);
        assignRows(shown, rows);
        empty.hidden = shown.length > 0;
        keyed(clips, shown.flatMap((clip) => pieces(clip.rows).map((piece, i) => ({ clip, piece, key: `${clip.job.id}/${i}` }))), (item) => item.key, makeClip);
      },
    };
  }

  function clipsOn(machine) {
    const clips = [];
    for (const job of panel.state.jobs) {
      const at = isWaiting(job) ? planOf(job) : job;
      if (!at || at.machine !== machine.id || !at.start) continue;
      const clip = { job, state: job.state === "stopping" ? "running" : job.state, start: at.start, end: at.end, cores: at.cores, gpu: at.gpu };
      if (clip.end > scale.from && clip.start < scale.from + scale.seconds) clips.push(clip);
    }
    const order = (clip) => (clip.state === "running" ? 0 : clip.state === "waiting" ? 2 : 1);
    return clips.sort((a, b) => order(a) - order(b) || a.start - b.start);
  }

  /* Give every clip a band of rows, one row for each core. A run that has started keeps its band. If no
   * band is wide enough the clip is split. */
  function assignRows(clips, rows) {
    const placed = [];
    for (const clip of clips) {
      const taken = new Array(rows).fill(false);
      for (const other of placed) {
        if (other.start < clip.end - 1 && clip.start < other.end - 1) other.rows.forEach((r) => { taken[r] = true; });
      }
      const band = (first) => Array.from({ length: clip.cores }, (_, i) => first + i);
      const free = (first) => first + clip.cores <= rows && band(first).every((r) => !taken[r]);
      let first = clip.state === "waiting" ? undefined : rowsOf.get(clip.job.id);
      if (first === undefined || !free(first)) first = taken.findIndex((_, r) => free(r));
      clip.rows = first >= 0 ? band(first) : taken.map((t, r) => (t ? -1 : r)).filter((r) => r >= 0).slice(0, clip.cores);
      if (first >= 0) rowsOf.set(clip.job.id, first);
      placed.push(clip);
    }
  }

  function pieces(rows) {
    const out = [];
    for (const row of rows) {
      const last = out[out.length - 1];
      if (last && last.top + last.count === row) last.count += 1;
      else out.push({ top: row, count: 1 });
    }
    return out;
  }

  // ------------------------------------------------------------------ clips

  function makeClip({ clip: { job: { id } } }) {
    const past = el("i", { class: "past" });
    const mark = el("span", { class: "mark" });
    const name = el("b");
    const share = el("em");
    const meta = el("small");
    const edge = el("i", { class: "edge" });
    const node = el("button", {
      type: "button",
      on: {
        click: () => panel.open(id),
        pointerdown: (event) => startDrag(event, id, event.target === edge),
        pointerenter: (event) => { panel.light(id); showClipTip(id, event.currentTarget); },
        pointerleave: () => { panel.light(null); panel.hideTip(); },
        focus: (event) => { if (event.currentTarget.matches(":focus-visible")) showClipTip(id, event.currentTarget); },
        blur: panel.hideTip,
      },
    }, past, el("span", { class: "line" }, mark, name, share), meta, edge);
    return { node, update: ({ clip, piece }) => placeClip({ node, past, mark, name, share, meta, edge }, clip, piece) };
  }

  /* Texts for a clip from long to short. A run of a batch is named by what is different in it. */
  function namesOf(job) {
    if (job.batch) {
      const values = job.own.map(([, value]) => value.replace(/\.mph$/, ""));
      const full = job.own.map(([name], i) => (name === "file" ? values[i] : `${name} ${values[i]}`));
      const short = job.own.map(([name], i) => (name === "file" && /\d+$/.test(values[i]) ? values[i].match(/\d+$/)[0] : values[i].split(" ")[0]));
      return [full.join(", "), full.join("\n"), values.join("\n"), short.join(", "), short.join("\n")];
    }
    const words = job.name.split(" ");
    return [job.name, job.name.split(",")[0], ...words.slice(1).map((_, i) => `${words.slice(0, words.length - 1 - i).join(" ").replace(/,$/, "")}…`), job.id];
  }

  function placeClip({ node, past, mark, name, share, meta, edge }, clip, piece) {
    const { job, state } = clip;
    const left = Math.max(0, scale.x(clip.start));
    const width = Math.max(3, Math.min(scale.width, scale.x(clip.end)) - left - 2);
    const height = piece.count * core - 2;
    const sign = job.warning ? "warned" : ["failed", "done"].includes(state) ? state : "";
    node.className = [
      "clip", hueOf(job.project), state, job.warning ? "warned" : "",
      panel.isLit(job) ? "lit" : "", panel.moving.includes(job.id) ? "moving" : "",
      width < 64 ? "narrow" : "", view.open && [job.id, job.batch].includes(view.open) && (!view.run || view.run === job.id) ? "picked" : "",
    ].filter(Boolean).join(" ");
    node.style.cssText = `left:${left}px;width:${width}px;top:${piece.top * core + 1}px;height:${height}px`;
    past.hidden = state !== "running";
    if (state === "running") past.style.width = `${Math.min(width, Math.max(0, scale.x(panel.state.now) - left))}px`;
    edge.hidden = state !== "waiting";

    // The mark of a done run gives way to its name. Failures and warnings keep theirs, colour alone is not enough.
    const room = width - (width < 64 ? 8 : 16);
    const lines = Math.floor((height + 3) / 16);
    const linesOf = (text) => (text ? text.split("\n").length : 0);
    const label = lines ? namesOf(job).find((text) => linesOf(text) <= lines && widthOf(text) <= room - (sign && sign !== "done" ? 15 : 0)) || "" : "";
    const marked = lines && sign && widthOf(label) + 15 <= room ? sign : "";
    const spare = room - widthOf(label) - (marked ? 15 : 0);
    redraw(mark, marked, () => (!marked ? null : marked === "warned" ? "!" : icon(marked)));
    setText(name, label);
    const percent = `${job.percent}%`;
    setText(share, state === "running" && label && widthOf(percent) + 8 <= spare ? percent : "");
    const more = [listed([job.id, plural(clip.cores, "core"), clip.gpu ? "GPU" : ""]), listed([job.id, plural(clip.cores, "core")]), job.id];
    setText(meta, label && label !== job.id && linesOf(label) < lines ? more.find((text) => widthOf(text) * 0.95 <= room) || "" : "");
    node.setAttribute("aria-label", `${job.id} ${job.name}, ${listed(job.own.map((p) => p.join(" ")))} ${state}, ${clock(clip.start)} to ${clock(clip.end)}`);
  }

  function showClipTip(id, target) {
    const job = panel.jobs.get(id);
    const at = job && (isWaiting(job) ? planOf(job) : job);
    if (!at) return;
    panel.showTip([
      el("b", null, job.name),
      el("dl", null, job.params.flatMap(([name, value]) => [el("dt", null, name), el("dd", null, value)])),
      el("span", null, listed([id, machineOf(at.machine).name, plural(at.cores, "core"), `${at.memory} GB`, at.gpu ? "GPU" : ""])),
      el("span", null, isActive(job) ? `${job.percent}%, ${span(job.end - panel.state.now)} left, ends ${clock(job.end)}`
        : isWaiting(job) ? `Starts ${clock(at.start)}, takes ${span(at.end - at.start)}` : `${job.state === "done" ? "Done" : job.state === "failed" ? "Failed" : "Stopped"} ${clock(job.end)}, took ${span(job.end - job.start)}`),
      job.warning || job.error ? el("span", { class: job.error ? "bad" : "warn" }, job.error || job.warning) : "",
      isWaiting(job) ? el("small", null, "Drag to move it. Drag its lower edge to change its cores.") : "",
    ], target);
  }

  // ------------------------------------------------------------------ dragging a waiting run

  /* The computer whose track is at this height, or the nearest within 30 px. */
  function laneAt(clientY) {
    let best = null;
    for (const [id, lane] of $("lanes").entries) {
      const box = lane.node.getBoundingClientRect();
      const away = Math.max(box.top - clientY, clientY - box.bottom, 0);
      if (away <= 30 && (!best || away < best.away)) best = { id, away };
    }
    return best && best.id;
  }

  function startDrag(event, id, byEdge) {
    const job = panel.jobs.get(id);
    if (event.button !== 0 || !job || !isWaiting(job) || !job.machine) return;
    const box = event.currentTarget.getBoundingClientRect();
    const grab = { x: event.clientX - box.left, y: event.clientY - box.top };
    const others = panel.state.jobs.filter((j) => isWaiting(j) && j.id !== id && j.machine)
      .sort((a, b) => a.start - b.start).map((j) => ({ id: j.id, machine: j.machine, middle: (j.start + j.end) / 2 }));
    const ghost = $("ghost");
    panel.drag(event, {
      title: job.batch ? `${batchOf(job.batch).name}, ${namesOf(job)[0]}` : job.name,
      jobs: [id],
      aim: byEdge ? (e) => aimCores(job, e.clientY - box.top) : (e) => aimPlace(id, e.clientX - grab.x, e.clientY, others),
      move: byEdge ? null : (e) => {
        ghost.hidden = false;
        ghost.className = hueOf(job.project);
        ghost.style.cssText = `left:${e.clientX - grab.x}px;top:${e.clientY - grab.y}px;width:${box.width}px;height:${box.height}px`;
      },
      end: () => { ghost.hidden = true; },
    });
  }

  /* A drop puts the run before the first one on that computer whose middle lies to the right. */
  function aimPlace(id, left, clientY, others) {
    const lane = laneAt(clientY);
    if (!lane) return null;
    const time = scale.from + ((left - $("axis").getBoundingClientRect().left) / scale.width) * scale.seconds;
    const there = others.filter((o) => o.machine === lane);
    const next = there.find((o) => o.middle > time);
    const place = next ? { before: next.id } : there.length ? { after: there[there.length - 1].id } : {};
    return { command: Object.assign({ action: "move", jobs: [id] }, place), lane };
  }

  function aimCores(job, height) {
    const allowed = CORES.filter((n) => n <= machineOf(job.machine).coreLimit);
    const cores = allowed.reduce((best, n) => (Math.abs(n - height / core) < Math.abs(best - height / core) ? n : best));
    return { command: { action: "set", jobs: [job.id], cores }, lane: job.machine };
  }

  Object.assign(panel, { CORES, drawTracks, namesOf });
})();
