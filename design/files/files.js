/* Job files. Keep every run in the path, including when the same name occurs several times. */
(function () {
  "use strict";
  const { $, el, button, icon, plural, redraw, send } = panel;
  const page = panel.addPage("files", "Files", `
    <div class="file-tools">
      <div class="file-info" id="file-info"></div>
      <input id="file-query" type="search" placeholder="Find jobs or files" aria-label="Find jobs or files">
      <select id="file-project" aria-label="Project"></select>
      <div class="file-actions"><button id="copy-files">Copy path</button><button class="danger" id="remove-files">Remove</button></div>
    </div>
    <div class="file-note" id="file-note" hidden></div>
    <div class="table file-table">
      <div class="head file-head">
        <input type="checkbox" id="file-all" aria-label="Select all listed finished files">
        <div><button class="plain" id="file-name">Name ↕</button> <small id="file-jobs"></small></div>
        <button class="plain" id="file-size">Size ↕</button><span>Show in folder</span>
      </div>
      <div id="file-rows"></div>
    </div>
    <dialog class="file-review" id="file-review" aria-labelledby="file-question"></dialog>`);
  const expanded = new Set(), foldedMatches = new Set(), checked = new Set(), copied = new Set();
  let project = "", query = "", order = "", descending = false, unfetched = false, visible = [], generation = 0;
  function size(mb) {
    const kb = mb * 1024;
    if (kb < 1) return Math.round(kb * 1024) + " B";
    if (kb < 999.5) return Math.round(kb * 10) / 10 + " KB";
    return mb >= 1024 ? (mb / 1024).toFixed(1) + " GB" : mb.toFixed(1) + " MB";
  }
  const sum = (list) => list.reduce((n, f) => n + f.mb, 0);
  const selected = (list) => list.filter((f) => checked.has(f.path));
  const toggle = (set, id) => set.has(id) ? set.delete(id) : set.add(id);
  const draw = () => panel.draw();
  function choose(files, on, folder) {
    unfetched = false;
    for (const f of files) {
      for (const path of copied) if (f.path.startsWith(path + "/")) copied.delete(path);
      on ? checked.add(f.path) : checked.delete(f.path);
    }
    if (on && folder) copied.add(folder);
    draw();
  }
  function box(node, files) {
    const count = selected(files).length;
    node.checked = count > 0 && count === files.length;
    node.indeterminate = count > 0 && count < files.length;
    node.disabled = !files.length;
  }
  function nodes(folder, files, path, depth) {
    const root = !depth, name = path.split("/").pop(), first = files[0];
    const leaf = first?.path === path;
    const open = !leaf && (query ? !foldedMatches.has(path) : expanded.has(path));
    const tick = el("input", { type: "checkbox", "aria-label": "Select " + path,
      on: { change: (e) => choose(files, e.target.checked, leaf || query ? null : path) } });
    box(tick, files);
    const label = button("", "file-label", () => {
      if (leaf) choose(files, !tick.checked);
      else { toggle(query ? foldedMatches : expanded, path); draw(); }
    });
    label.title = path;
    label.style.setProperty("--depth", depth);
    if (depth) label.append(el("i", { class: "twig" }));
    if (!leaf) {
      label.setAttribute("aria-expanded", String(open));
      label.append(icon("chevron", "chevron"));
    }
    label.append(leaf ? el("span", { class: "leaf file-icon" }, "▤") : icon("folder", "file-icon"));
    if (root) label.append(el("b", { class: "file-id" }, folder.id));
    label.append(el(leaf ? "span" : "b", { class: "filename" }, root ? folder.name : name));
    if (!leaf) label.append(el("small", { class: "file-count" }, plural(files.length, "file")));
    const reveal = button(icon("folder"), "file-reveal", () => send({ action: "reveal", folder: folder.id, subpath: path.slice(folder.id.length).replaceAll("/", "\\") }));
    reveal.title = "Show in folder · " + path;
    const rows = [el("div", { class: ["file-node", root ? "root" : "kind-" + first.category, tick.checked ? "checked" : "", open ? "open" : ""].join(" "), "data-id": path },
      tick, label, el("span", { class: "file-bytes" }, size(sum(files))), reveal)];
    if (open) {
      const children = new Map();
      for (const file of files) {
        const child = file.path.split("/").slice(0, depth + 2).join("/");
        if (!children.has(child)) children.set(child, []);
        children.get(child).push(file);
      }
      for (const [key, list] of children) rows.push(...nodes(folder, list, key, depth + 1));
    }
    return rows;
  }
  async function render() {
    const now = ++generation;
    const { folders, projects } = panel.state;
    redraw($("file-project"), projects, () => [new Option("All projects", ""), ...projects.map((p) => new Option(p, p))]);
    $("file-project").value = project;
    const entries = await Promise.all(folders.filter((f) => !project || f.project === project).map(async (folder) => {
      const files = (await window.sampleEngine.files(folder.id)).map((f) => ({ ...f, folder, path: [folder.id, f.category, f.name].join("/") }))
        .filter((f) => [f.path, folder.name, folder.project, folder.agent].join(" ").toLowerCase().includes(query));
      return { folder, files };
    }));
    if (now !== generation) return;
    const groups = entries.filter((e) => e.files.length || !query);
    if (order) groups.sort((a, b) => (descending ? -1 : 1) * (order === "size" ? sum(a.files) - sum(b.files) : a.folder.name.localeCompare(b.folder.name)));
    visible = groups.flatMap((e) => e.files);
    const list = selected(visible), active = list.some((f) => f.folder.open), fresh = list.some((f) => f.unfetched);
    const eligible = visible.filter((f) => !f.folder.open);
    box($("file-all"), eligible);
    $("file-jobs").textContent = plural(groups.length, "job");
    $("copy-files").disabled = !list.length;
    $("remove-files").disabled = !list.length || active;
    redraw($("file-info"), [list.length, visible.length, sum(list.length ? list : visible)], () => [
      el("b", null, list.length ? plural(list.length, "file") + " selected" : "Job files"),
      el("small", null, (list.length ? "" : plural(visible.length, "file") + " · ") + size(sum(list.length ? list : visible))),
      list.length ? button("Clear", "plain clear", clear) : null,
    ]);
    $("file-note").hidden = !active && !fresh;
    redraw($("file-note"), [active, fresh, unfetched], () => active ? "Files in active jobs can only be copied." : fresh
      ? el("label", null, el("input", { type: "checkbox", checked: unfetched, on: { change: (e) => { unfetched = e.target.checked; } } }), "Include uncollected results") : "");
    redraw($("file-rows"), [groups.map((e) => e.folder), query, [...expanded], [...foldedMatches], [...checked]], () => groups.length
      ? groups.flatMap(({ folder, files }) => nodes(folder, files, folder.id, 0)) : el("p", { class: "none" }, "No matching jobs or files."));
  }
  function clear() { checked.clear(); copied.clear(); unfetched = false; draw(); }
  $("file-all").onchange = (e) => choose(visible.filter((f) => !f.folder.open), e.target.checked);
  $("file-project").onchange = (e) => { project = e.target.value; clear(); };
  $("file-query").oninput = (e) => { query = e.target.value.toLowerCase().trim(); foldedMatches.clear(); clear(); };
  for (const key of ["name", "size"]) $("file-" + key).onclick = () => {
    descending = order === key ? !descending : key === "size";
    order = key;
    draw();
  };
  $("copy-files").onclick = async () => {
    const paths = new Set(selected(visible).map((f) => {
      const path = [...copied].find((p) => f.path.startsWith(p + "/")) || f.path;
      return f.folder.path + path.slice(f.folder.id.length).replaceAll("/", "\\");
    }));
    const text = [...paths].join("\n");
    try { await navigator.clipboard.writeText(text); }
    catch { window.prompt("Copy the selected paths", text); }
  };
  $("remove-files").onclick = async () => {
    const command = { action: "clean", paths: selected(visible).map((f) => f.path), unfetched };
    const preview = await window.sampleEngine.send(command);
    if (!preview.ok) return;
    const modal = $("file-review"), count = plural(preview.paths.length, "file");
    const cancel = button("Cancel", "", () => modal.close());
    const remove = button("Remove " + count, "danger", async () => {
      modal.close();
      if ((await send({ ...command, preview: preview.preview })).ok) clear();
    });
    const jobs = new Set(preview.paths.map((p) => p.split("/")[0]));
    modal.replaceChildren(el("h2", { id: "file-question" }, preview.paths.length ? "Remove " + count + "?" : "No files to remove"),
      el("p", null, size(preview.mb) + " · " + plural(jobs.size, "job") + " · Run history stays."),
      el("details", { open: true }, el("summary", null, "Selected paths"), el("ul", null,
        preview.paths.map((p) => el("li", null, p)), preview.kept ? el("li", { class: "warn" }, "Uncollected results stay.") : null)),
      el("div", { class: "file-actions" }, cancel, preview.paths.length ? remove : null));
    modal.showModal();
    cancel.focus();
  };
  Object.assign(page, {
    draw: render,
    async arrive({ folder }) {
      expanded.clear(); expanded.add(folder); project = query = $("file-query").value = "";
      clear();
      await render();
      $("file-rows").querySelector('[data-id="' + folder + '"]')?.scrollIntoView({ block: "center" });
    },
  });
})();
