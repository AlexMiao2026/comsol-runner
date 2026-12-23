/* COMSOL runner panel: the three pages, the line with the state of the whole queue, the question before
 * a running job is stopped, and the loop that draws a new state. */
(function () {
  "use strict";

  const { $, el, button, setText, redraw, view, isActive, isWaiting, plural, clock, span, hueOf, send } = panel;
  const PAGES = { queue: "drawQueue", files: "drawFiles", settings: "drawSettings" };
  const STATES = [["running", "running", isActive], ["waiting", "waiting", isWaiting], ["done", "done", (j) => j.state === "done"], ["failed", "failed", (j) => j.state === "failed"]];
  let heardAt = 0;

  // ------------------------------------------------------------------ pages

  function show(page) {
    view.page = page;
    panel.hideTip();
    panel.draw();
  }

  function draw() {
    for (const page of Object.keys(PAGES)) {
      $(`page-${page}`).hidden = page !== view.page;
      $(`to-${page}`).setAttribute("aria-current", page === view.page ? "page" : "false");
    }
    const running = panel.state.jobs.filter(isActive).length;
    const waiting = panel.state.jobs.filter(isWaiting).length;
    document.title = running || waiting ? `${running} running, ${waiting} waiting` : "COMSOL runner";
    panel[PAGES[view.page]]();
  }

  // ------------------------------------------------------------------ state of the whole queue

  function drawQueue() {
    const { jobs, projects, paused, now } = panel.state;
    const counts = STATES.map(([state, word, test]) => [state, word, jobs.filter(test).length]);
    redraw($("counts"), [counts, view.state], () => counts.filter(([state, , n]) => n || state !== "failed").map(([state, word, n]) => {
      const node = button("", `count ${state}`, () => { view.state = view.state === state ? "" : state; panel.draw(); });
      node.append(el("b", null, String(n)), word);
      node.title = `Show only what is ${word}`;
      node.setAttribute("aria-pressed", String(view.state === state));
      return node;
    }));
    const open = jobs.filter((j) => isActive(j) || isWaiting(j));
    const last = Math.max(0, ...open.map((j) => j.end || 0));
    setText($("finish"), paused ? "Paused, nothing new starts" : last ? `All done about ${clock(last)}` : "");
    $("finish").classList.toggle("warn", paused);
    setText($("pause-queue"), paused ? "Resume queue" : "Pause queue");
    $("pause-queue").title = paused ? "Let the queue go on" : "Start nothing new. Running jobs go on.";
    redraw($("share"), counts, () => ["done", "failed", "running", "waiting"].map((state) => el("i", { class: state, style: `flex-grow:${counts.find(([s]) => s === state)[2]}` })));

    const known = projects.filter((p) => jobs.some((j) => j.project === p));
    redraw($("projects"), [known, view.project], () => known.map((project) => {
      const node = button(project, `project ${hueOf(project)}`, () => { view.project = view.project === project ? "" : project; panel.draw(); });
      node.title = `Show only ${project}`;
      node.setAttribute("aria-pressed", String(view.project === project));
      return node;
    }));
    for (const node of $("zoom").children) node.setAttribute("aria-pressed", String(Number(node.value) === view.minutes));
    panel.drawTracks();
    panel.drawList();
  }

  /* The engine speaks at least every 2 seconds. After 5 silent seconds the panel says so. */
  function drawConnection() {
    const lost = performance.now() - heardAt > 5000;
    $("lost").hidden = !lost;
    $("live").classList.toggle("lost", lost);
    setText($("live"), lost ? `Last state of ${clock(panel.state.now)}` : clock(panel.state.now));
  }

  // ------------------------------------------------------------------ stopping

  /* Removing waiting jobs can be undone, so it needs no question. Stopping running ones cannot. */
  function askStop(ids) {
    const jobs = ids.map((id) => panel.jobs.get(id)).filter((j) => j && (j.state === "running" || isWaiting(j)));
    const running = jobs.filter((j) => j.state === "running");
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
    const waiting = jobs.length - running.length;
    dialog.replaceChildren(
      el("h2", { id: "stop-title" }, jobs.length === 1 ? `Stop ${first.name}?` : `Stop ${plural(jobs.length, "run")}?`),
      el("p", null, running.length === 1 ? `${first.id} has run for ${span(panel.state.now - first.start)} and is at ${first.percent}%.` : `${running.length} of them run now.`,
        waiting ? ` ${waiting} ${waiting === 1 ? "waits and leaves" : "wait and leave"} the queue.` : ""),
      el("label", null, `Tell ${[...new Set(jobs.map((j) => j.agent))].join(" and ")} why`, note),
      el("div", { class: "buttons" }, button("Cancel", "", () => dialog.close()), button("Stop, keep nothing", "danger", () => stop(false)), button("Stop, keep the solved steps", "danger solid", () => stop(true))));
    dialog.showModal();
  }

  // ------------------------------------------------------------------ start

  Object.assign(panel, { show, draw, drawQueue, askStop });

  for (const page of Object.keys(PAGES)) $(`to-${page}`).addEventListener("click", () => show(page));
  for (const node of $("zoom").children) node.addEventListener("click", () => { view.minutes = Number(node.value); panel.draw(); });
  $("pause-queue").addEventListener("click", () => send({ action: "queue", paused: !panel.state.paused }));
  $("start-engine").addEventListener("click", () => send({ action: "engine" }));
  $("find").addEventListener("input", (e) => { view.text = e.target.value.trim().toLowerCase(); panel.draw(); });
  $("more-ended").addEventListener("click", () => { view.allEnded = true; panel.draw(); });
  addEventListener("resize", () => panel.draw());

  window.runnerFeed.subscribe((next) => {
    panel.state = next;
    panel.jobs = new Map(next.jobs.map((j) => [j.id, j]));
    heardAt = performance.now();
    draw();
    drawConnection();
  });
  setInterval(drawConnection, 1000);
})();
