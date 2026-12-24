/* The page Queue: the state of the whole queue, filters, and the question before a running job is stopped.
 * The other files of this folder draw the schedule and the list and move jobs with the mouse. */
(function () {
  "use strict";

  const { $, el, button, setText, redraw, isActive, isWaiting, plural, send } = panel;
  const PRIORITY = { cutoff: "Cutoff", high: "High", medium: "Medium", low: "Low" };
  const HUES = 5;
  const STATES = [["running", "running", isActive], ["waiting", "waiting", isWaiting], ["done", "done", (j) => j.state === "done"], ["failed", "failed", (j) => j.state === "failed"], ["stopped", "stopped", (j) => j.state === "stopped"]];

  const queue = panel.addPage("queue", "Queue", `
    <div class="summary">
      <div id="counts" role="group" aria-label="Jobs by state"></div>
      <p id="finish"></p>
      <button type="button" id="pause-queue"></button>
    </div>
    <div id="share" aria-hidden="true"></div>

    <div id="history">
      <h2>Run timeline</h2>
      <p id="time-range"></p>
      <div class="segments" role="group" aria-label="Zoom">
        <button type="button" id="zoom-out" title="Zoom out" aria-label="Zoom out">−</button>
        <button type="button" id="zoom-in" title="Zoom in" aria-label="Zoom in">+</button>
      </div>
      <div id="zoom" class="segments" role="group" aria-label="Time shown">
        <button type="button" value="1">1 min</button>
        <button type="button" value="5">5 min</button>
        <button type="button" value="30">30 min</button>
        <button type="button" value="120">2 h</button>
        <button type="button" value="480">8 h</button>
        <button type="button" value="0">All</button>
      </div>
      <div class="segments">
        <button type="button" id="earlier" title="Earlier" aria-label="Earlier">←</button>
        <button type="button" id="later" title="Later" aria-label="Later">→</button>
        <button type="button" id="live-time">Live</button>
      </div>
    </div>
    <div id="tracks" role="group" aria-label="Run timeline">
      <button type="button" id="axis" title="Click a time to zoom in" aria-label="Zoom in on the time axis"></button>
      <div id="lanes"></div>
      <p id="run-detail" role="status"></p>
    </div>
    <div id="selection" role="table" aria-label="Selected run"></div>

    <div class="tools" id="tools">
      <h2>Job queue</h2>
      <div id="projects" role="group" aria-label="Projects"></div>
      <p class="hint">Click or scroll on the time axis to zoom.</p>
      <input type="search" id="find" placeholder="Find a name, file or value" aria-label="Find jobs by name, file or value">
    </div>
    <div class="tools" id="bulk" hidden></div>

    <div id="job-lists">
      <div class="table" id="list" role="table" aria-label="Waiting jobs">
        <div class="cells head" role="row">
          <div class="c-tick" role="columnheader"><input type="checkbox" id="tick-all" aria-label="Tick all open jobs shown"></div>
          <div role="columnheader"></div>
          <div class="c-name" role="columnheader" id="waiting-count">Waiting jobs</div>
          <div class="params" role="columnheader">Parameters</div>
          <div class="c-machine" role="columnheader">Target computer</div>
          <div class="c-cores" role="columnheader">Cores, memory</div>
          <div class="c-priority" role="columnheader">Priority</div>
          <div class="progress" role="columnheader">Status</div>
          <div class="c-act" role="columnheader"></div>
        </div>
        <div id="rows" role="rowgroup"></div>
        <p class="none" id="no-jobs" hidden></p>
      </div>
      <div class="table" id="finished" role="table" aria-label="Ended jobs">
        <div class="cells head" id="ended-head" role="row">
          <div role="columnheader"></div>
          <div role="columnheader"></div>
          <div class="c-name" role="columnheader" id="ended-count">Ended jobs</div>
          <div class="params" role="columnheader">Parameters</div>
          <div class="c-machine" role="columnheader">Ran on</div>
          <div class="c-cores" role="columnheader">Cores, memory</div>
          <div class="c-priority" role="columnheader">Priority</div>
          <div class="progress" role="columnheader">Result</div>
          <div role="columnheader"></div>
        </div>
        <div id="ended" role="rowgroup"></div>
        <p class="none" id="no-ended" hidden>No ended jobs.</p>
        <button type="button" class="small" id="older-runs" hidden>Show older runs</button>
      </div>
    </div>

    <dialog id="stop-dialog" aria-labelledby="stop-title"></dialog>
    <div id="drop-line" aria-hidden="true" hidden></div>
    <div id="drop" role="status" hidden></div>`);

  const view = {
    open: null, // id of the job or batch whose details are shown
    run: null, // id of the run shown in an open batch
    ticked: new Set(), // ids of jobs and batches
    state: "", project: "", text: "",
    minutes: new URLSearchParams(location.hash.slice(1)).get("scene") === "cutoff" ? 5 : 0,
  };

  // ------------------------------------------------------------------ jobs

  const jobOf = (id) => queue.jobs.get(id);
  const isEnded = (job) => ["done", "failed", "stopped"].includes(job.state);
  const batchOf = (id) => panel.state.batches.find((b) => b.id === id);
  const queueOrder = (a, b) => {
    const levels = Object.keys(PRIORITY);
    return levels.indexOf(a.priority) - levels.indexOf(b.priority) || a.order - b.order;
  };
  // Archived attempts have a separate row key but keep the original job's colour.
  function hueOf(job) {
    const number = /^J(\d+)(?:\.(\d+))?$/.exec(job.originalId || job.id);
    if (!number) return "hue-rest";
    return `hue-${(Number(number[1]) + Number(number[2] || 1) + HUES - 2) % HUES}`;
  }

  function span(seconds) {
    const minutes = Math.round(seconds / 60);
    if (minutes < 1) return "under 1 min";
    return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  }

  // ------------------------------------------------------------------ state of the whole queue

  function draw() {
    queue.collectJobs();
    const { jobs, projects, paused } = panel.state;
    const counts = STATES.map(([state, word, test]) => [state, word, panel.state.runCounts[state] ?? jobs.filter(test).length]);
    redraw($("counts"), [counts, view.state], () => counts.filter(([state, , n]) => n || state !== "failed").map(([state, word, n]) => {
      const node = button("", `count ${state}`, () => { view.state = view.state === state ? "" : state; panel.draw(); });
      node.append(el("b", null, String(n)), word);
      node.title = `Show only what is ${word}`;
      node.setAttribute("aria-pressed", String(view.state === state));
      return node;
    }));
    setText($("finish"), paused ? "Paused, nothing new starts" : "");
    $("finish").classList.toggle("warn", paused);
    setText($("pause-queue"), paused ? "Resume queue" : "Pause queue");
    $("pause-queue").title = paused ? "Let the queue go on" : "Start nothing new. Running jobs go on.";
    redraw($("share"), counts, () => ["done", "failed", "stopped", "running", "waiting"].map((state) => el("i", { class: state, style: `flex-grow:${counts.find(([s]) => s === state)[2]}` })));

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

  // ------------------------------------------------------------------ stopping

  /* Removing waiting jobs can be undone, so it needs no question. Stopping running ones cannot. */
  function askStop(ids) {
    const jobs = ids.map(jobOf).filter((j) => j && (isActive(j) || isWaiting(j)));
    const running = jobs.filter(isActive);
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

  $("pause-queue").addEventListener("click", () => send({ action: "queue", paused: !panel.state.paused }));
  $("find").addEventListener("input", (e) => { view.text = e.target.value.trim().toLowerCase(); panel.draw(); });
  $("older-runs").addEventListener("click", () => window.sampleEngine.olderRuns());
  Object.assign(queue, { PRIORITY, view, draw, askStop, jobOf, isEnded, batchOf, queueOrder, hueOf, span });
})();
