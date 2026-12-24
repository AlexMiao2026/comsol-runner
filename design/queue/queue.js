/* Queen keeps the schedule and the list on the same filters. */
(function () {
  "use strict";

  const { $, el, button, setText, redraw, isActive, isWaiting, plural, send } = panel;
  const STATES = [["running", "running", isActive], ["waiting", "queued", isWaiting], ["done", "done", (j) => j.state === "done"], ["failed", "failed", (j) => j.state === "failed"], ["stopped", "stopped", (j) => j.state === "stopped"]];

  const queue = panel.addPage("queue", "Queen", `
    <div class="summary">
      <div id="counts" role="group" aria-label="Jobs by state"></div>
      <p id="finish"></p>
      <button type="button" id="pause-queue"></button>
    </div>

    <div id="history">
      <h2>Run timeline</h2>
      <p id="time-range"></p>
      <button id="compress-idle" type="button" aria-pressed="false">Compress idle</button>
      <div class="segments" role="group" aria-label="Zoom">
        <button type="button" id="zoom-out" title="Zoom out" aria-label="Zoom out">−</button>
        <button type="button" id="zoom-in" title="Zoom in" aria-label="Zoom in">+</button>
      </div>
      <div class="segments">
        <button type="button" id="earlier" title="Earlier" aria-label="Earlier">←</button>
        <button type="button" id="later" title="Later" aria-label="Later">→</button>
        <button type="button" id="live-time">Live</button>
      </div>
    </div>
    <div id="tracks" role="group" aria-label="Run timeline">
      <div class="scale">
        <button type="button" id="axis" aria-label="Zoom in on the time axis"></button>
        <b id="now"></b><span class="next-heading" id="next-heading">Next up</span>
      </div>
      <div id="lanes"></div>
    </div>
    <div id="job-menu" class="priority-menu" role="menu" aria-label="Job actions" popover></div>

    <div class="tools" id="tools">
      <h2>Job queue</h2>
      <button type="button" class="small plain" id="all-jobs">All jobs ↗</button>
      <div id="projects" role="group" aria-label="Projects"></div>
      <p class="hint">Drag the dots to reorder. Right-click a job for options.</p>
      <input type="search" id="find" placeholder="Find a name, file or value" aria-label="Find jobs by name, file or value">
    </div>
    <div class="tools" id="bulk" hidden></div>

    <div id="list" class="table" role="table" aria-label="Job queue">
      <div class="cells head" role="row">
        <div role="columnheader"></div>
        <div class="c-tick" role="columnheader"><input type="checkbox" id="tick-all" aria-label="Tick all shown queued jobs"></div>
        <div class="c-id" role="columnheader">ID</div>
        <div class="c-name" role="columnheader">Job</div>
        <div class="c-machine" role="columnheader">Platform</div>
        <div class="c-cores" role="columnheader">CPU</div>
        <div class="c-memory" role="columnheader">Memory</div>
        <div class="c-gpu" role="columnheader">GPU</div>
        <div class="c-priority" role="columnheader">Priority</div>
        <div class="progress" role="columnheader">Status</div>
        <div class="c-time" role="columnheader">Start time</div>
        <div class="c-time" role="columnheader">End time</div>
        <div class="c-time" role="columnheader">Elapsed</div>
        <div class="c-act" role="columnheader"></div>
      </div>
      <div id="active" role="rowgroup"></div>
      <div id="rows" role="rowgroup"></div>
      <p class="none" id="no-jobs" hidden>No active or queued jobs.</p>
      <div class="finished-heading">
        <button type="button" class="small plain" id="toggle-finished" aria-controls="ended"></button>
        <button type="button" class="small plain" id="finished-jobs">View in Jobs ↗</button>
      </div>
      <div id="ended" role="rowgroup">
        <div id="ended-rows"></div>
        <p class="none" id="no-ended" hidden>No finished jobs.</p>
        <button type="button" class="small" id="older-runs" hidden>Show older runs</button>
      </div>
    </div>

    <div id="drop-line" aria-hidden="true" hidden></div>
    <div id="drop" role="status" hidden></div>`);

  const selection = panel.makeSelection();
  const view = {
    collapsed: false,
    ticked: new Set(), // ids of jobs and batches
    state: "", project: "", text: "",
  };

  function matches(entry) {
    if (view.project && entry.project !== view.project) return false;
    if (view.state && !entry.jobs.some((j) => view.state === "running" ? isActive(j) : j.state === view.state)) return false;
    return panel.matchesText(entry, view.text);
  }

  // ------------------------------------------------------------------ state of the whole queue

  function draw() {
    const { jobs, projects, paused } = panel.state;
    const counts = STATES.map(([state, word, test]) => [state, word, panel.state.runCounts[state] ?? jobs.filter(test).length]);
    redraw($("counts"), [counts, view.state], () => counts.filter(([state, , n]) => n || state !== "failed").map(([state, word, n]) => {
      const node = button("", `count ${state}`, () => {
        view.state = view.state === state ? "" : state;
        if (["done", "failed", "stopped"].includes(view.state)) view.collapsed = false;
        panel.draw();
      });
      node.append(el("b", null, String(n)), word);
      node.title = `Show only what is ${word}`;
      node.setAttribute("aria-pressed", String(view.state === state));
      return node;
    }));
    setText($("finish"), paused ? "Paused, nothing new starts" : "");
    $("finish").classList.toggle("warn", paused);
    setText($("pause-queue"), paused ? "Resume queue" : "Pause queue");
    $("pause-queue").title = paused ? "Let the queue go on" : "Start nothing new. Running jobs go on.";
    const known = projects.filter((p) => jobs.some((j) => j.project === p));
    redraw($("projects"), [known, view.project], () => known.map((project) => {
      const node = button(project, "project", () => { view.project = view.project === project ? "" : project; panel.draw(); });
      node.title = `Show only ${project}`;
      node.setAttribute("aria-pressed", String(view.project === project));
      return node;
    }));
    queue.drawTracks();
    queue.drawList();
  }

  $("all-jobs").addEventListener("click", () => panel.show("jobs", { filter: "all" }));
  $("finished-jobs").addEventListener("click", () => panel.show("jobs", { filter: "finished" }));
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
