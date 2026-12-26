/* The browser keeps its own filters and selected job. */
(function () {
  "use strict";

  const { $, el, button, redraw, keyed, resources, times, hueOf,
    STATUS, priorityMark, priorityLabel, isEnded, matchesText } = panel;
  const page = panel.addPage("jobs", "Jobs", `
    <aside aria-label="Job list">
      <input type="search" id="job-query" placeholder="Find jobs" aria-label="Find jobs">
      <div class="job-filters">
        <select id="job-filter" aria-label="Job status">
          <option value="all">All</option>
          <option value="running">Running</option>
          <option value="queued">Queued</option>
          <option value="finished">Finished</option>
          <option value="failed">Failed</option>
          <option value="stopped">Stopped</option>
        </select>
        <button type="button" id="job-reverse" class="small plain" aria-pressed="false">⇅ Reverse</button>
      </div>
      <div class="job-choices">
        <div id="job-options"></div>
        <button type="button" id="jobs-more" class="small">Show older runs</button>
      </div>
    </aside>
    <div id="inspection"></div>
    <p class="none" id="no-matches">No jobs match this selection.</p>`);
  const selection = panel.makeSelection();
  let reverse = false;

  function matches(entry) {
    const state = $("job-filter").value;
    const fits = state === "all" || state === entry.state || (state === "running" && entry.active.length) ||
      (state === "queued" && entry.waiting.length) || (state === "finished" && isEnded(entry));
    return fits && matchesText(entry, $("job-query").value.trim());
  }

  function makeChoice({ id }) {
    const pick = () => { selection.select(id); panel.draw(); };
    const node = button("", "job-choice", pick);
    node.addEventListener("contextmenu", (event) => {
      const entry = panel.entries.find((e) => e.id === id);
      if (!entry?.waiting.length) return;
      event.preventDefault();
      pick();
      panel.showPriority(entry, node, event);
    });
    return {
      node,
      update(entry) {
        const { name, state, originalId, priority } = entry;
        const { machine, cores } = resources(entry);
        const progress = entry.active.length ? entry.percent + "%" : times(entry).elapsed;
        node.className = "job-choice " + hueOf(entry.jobs[0]);
        node.title = [entry.label || id, name, entry.file, entry.project, entry.agent].filter(Boolean).join(" · ");
        node.setAttribute("aria-pressed", String(id === selection.open));
        redraw(node, [name, state, machine, cores, priority, progress], () => [
          el("span", { class: "job-tile" }, originalId || id),
          el("span", { class: "identity" },
            el("span", null, el("b", null, name), el("small", { class: state }, STATUS[state])),
            el("span", null, el("small", null, machine), el("small", null, cores), priorityMark(priority), el("small", null, progress))),
        ]);
      },
    };
  }

  function makeInspector({ id }) {
    const heading = el("div", { class: "job-heading" });
    const metrics = el("div", { class: "metrics" });
    const detail = page.makeDetail(id);
    const node = el("article", { class: "inspector" }, heading, metrics, detail.node);
    const metric = (name, value, hint, title = "") =>
      el("div", { title }, el("small", null, name), el("b", null, value), el("small", null, hint));
    return {
      node,
      update(entry) {
        const job = entry.jobs.find((j) => j.id === selection.run);
        const item = job || entry;
        const { machine, cores, memory, gpu } = resources(item);
        const { start, end, elapsed, hint } = times(item);
        const { priority, state, name, file, project } = item;
        const status = STATUS[job?.paused ? "paused" : state];
        const progress = entry.active.length ? item.percent + "%" : status;
        const stage = item.stage || item.why || (entry.batch && !job ? panel.plural(entry.jobs.length, "run") : "");
        node.className = "inspector " + hueOf(job || entry.jobs[0]);
        redraw(heading, [item.id, name, status, file, machine], () => [
          el("span", { class: "job-tile" }, item.originalId || item.id),
          el("div", null, el("h2", null, name, " ", el("small", { class: state }, status)),
            el("small", null, [file || item.label, project, machine].filter(Boolean).join(" · "))),
          button("Timeline ↗", "small", () => panel.show("queue")),
        ]);
        redraw(metrics, [hint, elapsed, cores, memory, machine, gpu, progress, stage, priority], () => [
          metric("Elapsed", elapsed, start + " – " + end, hint),
          metric("CPU", cores, machine),
          metric("Memory", memory, "GPU " + gpu),
          metric("Progress", progress, stage),
          metric("Priority", priorityLabel(priority), ""),
        ]);
        const progressCell = metrics.children[3];
        progressCell.classList.toggle("live-metric", Boolean(entry.active.length));
        if (entry.active.length) progressCell.style.setProperty("--done", progress);
        detail.update(entry);
      },
    };
  }

  function draw() {
    const entries = panel.entries.filter(matches);
    if (reverse) entries.reverse();
    const selected = entries.find((e) => e.id === selection.open) || entries[0];
    const previous = $("job-options").querySelector('[aria-pressed="true"]');
    if (selected && selected.id !== selection.open) selection.select(selected.id);
    $("job-reverse").setAttribute("aria-pressed", String(reverse));
    $("jobs-more").hidden = panel.state.timeline.runs.length >= panel.state.timeline.total;
    $("no-matches").hidden = Boolean(selected);
    $("inspection").hidden = !selected;
    keyed($("job-options"), entries, (e) => e.id, makeChoice);
    keyed($("inspection"), selected ? [selected] : [], (e) => e.id, makeInspector);
    const picked = $("job-options").entries.get(selected?.id)?.node;
    if (picked && picked !== previous) picked.scrollIntoView({ block: "nearest" });
  }

  $("job-query").addEventListener("input", draw);
  $("job-filter").addEventListener("change", draw);
  $("job-reverse").addEventListener("click", () => { reverse = !reverse; draw(); });
  $("jobs-more").addEventListener("click", () => window.sampleEngine.olderRuns());
  Object.assign(page, {
    draw, selection,
    arrive({ id, filter }) {
      $("job-query").value = "";
      $("job-filter").value = filter || "all";
      if (id) selection.select(id);
      draw();
    },
  });
})();
