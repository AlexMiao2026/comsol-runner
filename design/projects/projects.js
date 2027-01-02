/* Each selection has its own jobs, file totals and links into the other pages. */
(function () {
  "use strict";
  const { $, el, icon, button, keyed, redraw, setText, plural, show, isActive, isWaiting, isEnded } = panel;
  const page = panel.page("projects");
  let selected = "", mode = "all", order = 0;
  const hasLiveData = job => isActive(job) && !job.lastSeen;
  function projects() {
    const result = new Map();
    function group(name) {
      if (!result.has(name)) result.set(name, {
        name, tone: "hue-" + [2, 1, 0, 3, 4][result.size % 5], jobs: [], folders: [], files: 0,
        running: 0, queued: 0, failed: 0, done: 0, stopped: 0, idle: true
      });
      return result.get(name);
    }
    panel.state.projects.forEach(group);
    for (const entry of panel.entries) {
      const item = group(entry.project);
      item.jobs.push(entry);
      for (const job of entry.jobs) {
        if (job.state === "done" || job.state === "stopped") item[job.state]++;
        if (hasLiveData(job)) item.running++;
        if (isWaiting(job)) item.queued++;
        if (job.state === "failed") item.failed++;
        if (isActive(job) || isWaiting(job)) item.idle = false;
      }
    }
    for (const folder of panel.state.folders) {
      const item = group(folder.project);
      item.folders.push(folder);
      item.files += folder.files;
    }
    const query = $("project-query").value.trim().toLowerCase();
    const filter = $("project-filter").value;
    const shown = [...result.values()].filter(p => {
      if (filter !== "all" && !p[filter]) return false;
      if (p.name.toLowerCase().includes(query)) return true;
      p.jobs = p.jobs.filter(entry => panel.matchesExperiment(entry.experiment, query));
      return p.jobs.length > 0;
    });
    if (order) shown.sort((a,b) => order * a.name.localeCompare(b.name));
    return shown;
  }
  const mark = () => el("span", { class: "project-icon" }, icon("toprojects"));
  function pick(name) {
    if (selected !== name) {
      selected = name;
      mode = "all";
      $("project-body").scrollTop = 0;
    }
  }
  function option({ name }) {
    const node = button("", "", () => { pick(name); draw(); });
    return { node, update(item) {
      node.className = "project-choice " + item.tone;
      node.setAttribute("aria-pressed", String(name === selected));
      const { running, queued, failed, idle } = item;
      redraw(node, [running, queued, failed, idle], () => [
        mark(), el("span", { class:"project-item" },
          el("b", null, name),
          el("small", null, idle ? "Idle" : [running && running + " running", queued && queued + " queued"].filter(Boolean).join(" · ") || "Last seen")),
        failed ? el("small", { class:"issue" }, failed + " failed") : icon("chevron")
      ]);
    }};
  }
  function makeRun({ id }) {
    const identity = el("span", { class:"project-job-name" });
    const state = el("span", { class:"run-state" });
    const platform = el("span", { class:"run-platform" });
    const cpu = el("span", { class:"run-cores" });
    const level = el("span", { class:"run-level" });
    const elapsed = el("span", { class:"run-elapsed" });
    const node = button([identity, platform, cpu, level, state, elapsed, icon("external")], "project-columns run-link",
      () => show("jobs", { id }));
    return { node, update(entry) {
      const { machine, cores } = panel.resources(entry);
      const text = entry.lastSeen ? "Last seen" : panel.STATUS[entry.state];
      const percent = entry.active.length && !entry.lastSeen ? entry.percent : null;
      const badge = panel.displayId(entry);
      const name = entry.name + (entry.batch ? " · " + plural(entry.jobs.length,"run") : "");
      node.title = "Open " + panel.jobHint(entry) + " · " + name + " in Jobs";
      redraw(identity, [name, badge], () => [
        el("b", { class: "job-number " + panel.hueOf(entry.jobs[0]) }, badge), el("span", null, name)]);
      setText(platform, machine);
      setText(cpu, cores.replace(/ cores?$/, ""));
      redraw(level, entry.priority, () => panel.priorityLabel(entry.priority));
      redraw(state, [text, percent], () => {
        state.className = "run-state " + (entry.lastSeen ? "offline-run" : entry.state);
        return [el("span", null, text), percent != null ? el("b", null, percent + "%") : "",
          percent != null ? el("i", { style:"--percentage:" + percent + "%" }) : ""];
      });
      setText(elapsed, panel.times(entry).elapsed);
    }};
  }
  function draw() {
    const shown = projects();
    const current = shown.find(p => p.name === selected) || shown[0];
    if (current) pick(current.name);
    keyed($("project-options"), shown, p => p.name, option);
    $("project-body").hidden = !current;
    $("no-projects").hidden = Boolean(current);
    if (!current) return;
    const { tone, name, files, running, queued, failed, folders, jobs } = current;
    const about = plural(folders.length, "job folder") + " · " + plural(files, "file");
    redraw($("project-identity"), [name, about], () => [
      el("span", { class: tone }, mark()), el("div", null, el("h3", null, name), el("small", null, about))
    ]);
    const sizes = panel.storageTotals(folders);
    const metrics = [["Running", running, "running"], ["Queued", queued, "waiting"],
      ["Done", current.done], ["Failed", failed, failed ? "failed" : ""], ["Stopped", current.stopped]];
    redraw($("project-metrics"), metrics, () => metrics.map(([title, value, kind]) =>
      el("div", { class:kind || "" }, el("small", null, title), el("b", null, value))));
    panel.showStorage($("project-storage"), sizes);
    for (const tab of pageTabs) tab.setAttribute("aria-pressed",String(mode === tab.dataset.mode));
    const rows = jobs.filter(job => mode === "all" || (mode === "active" && job.active.length)
      || (mode === "waiting" && job.waiting.length) || (mode === "ended" && isEnded(job)));
    panel.drawGroups($("project-runs"), rows.sort(panel.experimentOrder), makeRun);
    $("project-no-runs").hidden = Boolean(rows.length);
    $("project-columns").hidden = !rows.length;
  }
  const pageTabs = document.querySelectorAll(".job-modes button");
  for (const tab of pageTabs) tab.onclick = () => { mode = tab.dataset.mode; draw(); };
  $("project-query").before(icon("search"));
  $("project-query").oninput = draw;
  $("project-filter").onchange = draw;
  $("project-sort").onclick = () => {
    order = order === 1 ? -1 : 1;
    setText($("project-sort"), order === 1 ? "A–Z ↑" : "Z–A ↓");
    $("project-sort").title = order === 1 ? "Sort by name from Z to A" : "Sort by name from A to Z";
    draw();
  };
  for (const id of ["queue","files"]) {
    const link = $("project-" + id);
    link.append(icon("external"));
    link.onclick = () => show(id, { project:selected });
  }
  Object.assign(page, { draw, arrive({project}) {
    $("project-query").value = "";
    $("project-filter").value = "all";
    pick(project);
    draw();
    $("project-options").querySelector('[aria-pressed=true]')?.scrollIntoView({block:"nearest"});
  }});
})();
