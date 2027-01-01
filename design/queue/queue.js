/* Queen keeps the schedule and the list on the same filters. */
(function () {
  "use strict";

  const { $, el, button, redraw, isActive, isWaiting, icon, send } = panel;
  const STATES = [["running", "running", runningNow], ["waiting", "queued", isWaiting], ["done", "done", (j) => j.state === "done"], ["failed", "failed", (j) => j.state === "failed"], ["stopped", "stopped", (j) => j.state === "stopped"]];

  const queue = panel.page("queue");

  const selection = panel.makeSelection();
  const view = {
    collapsed: false,
    ticked: new Set(), // ids of jobs and batches
    state: "", project: "", text: "",
  };

  function runningNow(job) {
    return isActive(job) && !job.lastSeen;
  }

  function matches(entry) {
    if (view.project && entry.project !== view.project) return false;
    if (view.state && !entry.jobs.some((j) => view.state === "running" ? runningNow(j) : j.state === view.state)) return false;
    return panel.matchesText(entry, view.text);
  }

  // ------------------------------------------------------------------ state of the whole queue

  function draw() {
    const { projects, paused, runCounts } = panel.state;
    const all = [...panel.jobs.values()];
    const known = [...new Set([...projects, ...all.map((job) => job.project)])].filter(Boolean);
    if (!known.includes(view.project)) view.project = "";
    redraw($("projects"), known, () => [new Option("All projects", ""), ...known.map((name) => new Option(name, name))]);
    $("projects").value = view.project;
    const jobs = view.project ? all.filter((job) => job.project === view.project) : all;
    const counts = STATES.map(([state, word, test]) => [state, word, (!view.project ? runCounts[state] : undefined) ?? jobs.filter(test).length]);
    redraw($("counts"), [counts, view.state], () => counts.map(([state, word, n]) => {
      const node = button("", `count ${state}`, () => {
        view.state = view.state === state ? "" : state;
        if (["done", "failed", "stopped"].includes(view.state)) view.collapsed = false;
        panel.draw();
      });
      const total = counts.reduce((sum, item) => sum + item[2], 0);
      const bins = Math.min(30, total);
      const lit = total ? Math.round(n * bins / total) : 0;
      const title = word.charAt(0).toUpperCase() + word.slice(1);
      const grid = el("span", { class: "matrix", "aria-hidden": "true" });
      for (let i = 0; i < bins; i++) grid.append(el("i", { class: i < lit ? "filled" : "" }));
      node.append(el("span", { class: "count-title" }, icon("stat" + state), title), el("b", null, String(n)), grid);
      node.title = n + " of " + total + " jobs " + word + ". " + (view.state === state ? "Show all states" : "Filter by state");
      node.setAttribute("aria-pressed", String(view.state === state));
      return node;
    }));
    redraw($("pause-queue"), paused, () => [icon(paused ? "running" : "paused"), paused ? "Resume queue" : "Pause queue"]);
    $("pause-queue").title = paused ? "Let the queue go on" : "Start nothing new. Running jobs go on.";
    $("reset-filter").hidden = !view.state;
    if (view.state) panel.setText($("reset-filter"), panel.STATUS[view.state] + "  ×");
    queue.drawTracks();
    queue.drawList();
  }

  $("reset-filter").onclick = () => { view.state = ""; panel.draw(); };
  queue.arrive = ({ project }) => {
    Object.assign(view, { project, state: "", text: "" });
    $("find").value = "";
    $("list").scrollTop = $("page-queue").scrollTop = 0;
    draw();
  };
  $("projects").before(icon("folder"));
  $("find").before(icon("search"));
  $("compress-idle").prepend(icon("compress"));
  $("projects").addEventListener("change", (e) => { view.project = e.target.value; panel.draw(); });
  $("toggle-finished").addEventListener("click", () => {
    view.collapsed = !view.collapsed;
    if (view.collapsed && $("ended").querySelector(".opened")) selection.select(null);
    panel.draw();
  });
  $("pause-queue").addEventListener("click", () => send({ action: "queue", paused: !panel.state.paused }));
  $("find").addEventListener("input", (e) => { view.text = e.target.value.trim().toLowerCase(); panel.draw(); });
  $("older-runs").addEventListener("click", () => window.sampleEngine.olderRuns());
  function open(id) {
    const { open, run } = selection;
    selection.select(id === open || id === run ? null : id);
    const selected = selection.open;
    if (selected && panel.isEnded(panel.jobOf(selected) || {})) view.collapsed = false;
    panel.draw();
    if (selected) $("list").querySelector(".opened")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function inspect(id) {
    const target = selection.open === id && selection.run ? selection.run : id;
    panel.show("jobs", { id: target });
  }

  Object.assign(queue, { view, selection, draw, matches, open, inspect });
})();
