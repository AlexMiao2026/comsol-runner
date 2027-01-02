/* Queen keeps separate filters for the schedule and the list. */
(function () {
  "use strict";

  const { $, redraw, isActive, isWaiting, icon, send } = panel;
  const STATES = [["running", "running", runningNow], ["waiting", "queued", isWaiting], ["done", "done", (j) => j.state === "done"], ["failed", "failed", (j) => j.state === "failed"], ["stopped", "stopped", (j) => j.state === "stopped"]];

  const queue = panel.page("queue");

  const timelineFilters = { state: "", project: "", text: "" };
  const selection = panel.makeSelection();
  const view = {
    collapsed: new Set(),
    ticked: new Set(), // ids of jobs and batches
    state: "", project: "", text: "",
  };

  function runningNow(job) {
    return isActive(job) && !job.lastSeen;
  }

  function matches(entry, filters = view) {
    if (filters.project && entry.project !== filters.project) return false;
    if (filters.state && !entry.jobs.some((j) => filters.state === "running" ? runningNow(j) : j.state === filters.state)) return false;
    return panel.matchesText(entry, filters.text);
  }

  function filtersFor(prefix, filters) {
    const project = $(prefix + "projects"), state = $(prefix + "counts"), find = $(prefix + "find");
    project.before(icon("folder"));
    find.before(icon("search"));
    const update = () => {
      Object.assign(filters, { project: project.value, state: state.value, text: find.value.trim().toLowerCase() });
      if (filters === view) {
        $("list").scrollTop = 0;
        if (state.value) view.collapsed.delete(state.value === "waiting" ? "queued" : state.value === "running" ? "running" : "finished");
      }
      panel.draw();
    };
    project.onchange = state.onchange = find.oninput = update;
    return (known, all) => {
      if (!known.includes(filters.project)) filters.project = "";
      redraw(project, known, () => [new Option("All projects", ""), ...known.map((name) => new Option(name, name))]);
      project.value = filters.project;
      const jobs = filters.project ? all.filter((job) => job.project === filters.project) : all;
      const counts = STATES.map(([key, word, test]) => [key, word, (!filters.project ? panel.state.runCounts[key] : undefined) ?? jobs.filter(test).length]);
      redraw(state, counts, () => [new Option("All states", ""),
        ...counts.map(([key, word, n]) => new Option(word[0].toUpperCase() + word.slice(1) + " (" + n + ")", key))]);
      state.value = filters.state;
    };
  }

  const drawTimelineFilters = filtersFor("timeline-", timelineFilters);
  const drawQueueFilters = filtersFor("", view);

  function draw() {
    const { projects, paused } = panel.state;
    const all = [...panel.jobs.values()];
    const known = [...new Set([...projects, ...all.map((job) => job.project)])].filter(Boolean);
    drawTimelineFilters(known, all);
    drawQueueFilters(known, all);
    $("pause-queue").setAttribute("aria-pressed", String(paused));
    redraw($("pause-queue"), paused, () => [icon(paused ? "running" : "paused"), paused ? "Resume" : "Pause"]);
    $("pause-queue").title = paused ? "Resume the queue." : "Pause new starts. Running jobs continue.";
    queue.drawTracks();
    queue.drawList();
  }

  window.addEventListener("pagechange", () => {
    if (!$("page-queue").hidden) $("list").scrollTop = $("page-queue").scrollTop = 0;
  });
  queue.arrive = ({ project }) => {
    for (const filters of [view, timelineFilters]) Object.assign(filters, { project, state: "", text: "" });
    $("find").value = $("timeline-find").value = "";
    draw();
  };
  $("compress-idle").prepend(icon("compress"));
  for (const group of ["running", "queued", "finished"]) {
    $("toggle-" + group).onclick = () => {
      if (!view.collapsed.delete(group)) view.collapsed.add(group);
      panel.draw();
    };
  }
  $("pause-queue").addEventListener("click", () => send({ action: "queue", paused: !panel.state.paused }));
  $("older-runs").addEventListener("click", () => window.sampleEngine.olderRuns());
  function open(id) {
    const { open, run } = selection;
    const job = panel.jobOf(id);
    const group = job && (isActive(job) ? "running" : isWaiting(job) ? "queued" : "finished");
    const reveal = group && view.collapsed.delete(group);
    selection.select(!reveal && (id === open || id === run) ? null : id);
    const selected = selection.open;
    panel.draw();
    if (selected) $("list").querySelector(".opened")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function inspect(id) {
    const target = selection.open === id && selection.run ? selection.run : id;
    panel.show("jobs", { id: target });
  }

  Object.assign(queue, { view, timelineFilters, selection, draw, matches, open, inspect });
})();
