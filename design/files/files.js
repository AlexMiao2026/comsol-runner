/* The list and tree use the same selection of exact paths. Times are local. */
(function () {
  "use strict";
  const { $, el, button, icon, plural, redraw, send, size, categories, showStorage } = panel;
  const page = panel.addPage("files", "Files", `
    <div class="storage" id="storage"></div>
    <div class="file-tools">
      <div id="file-modes" aria-label="File view" role="group">
        <button id="as-list">List</button><button id="as-tree">Tree</button>
      </div>
      <div class="file-info" id="file-info"></div>
      <label class="file-search"><input id="file-query" type="search" placeholder="Find jobs or files" aria-label="Find jobs or files"></label>
      <select id="file-project" aria-label="Project"></select>
      <div class="file-actions"><button id="copy-files">Copy path</button><button class="danger" id="remove-files">Remove</button></div>
    </div>
    <div class="file-note" id="file-note" hidden></div>
    <div class="table file-table" id="file-table">
      <div class="head file-head" id="file-head">
        <input type="checkbox" id="file-all" aria-label="Select all matching finished files">
      </div>
      <div id="file-rows"></div>
      <button type="button" id="more-files" hidden>Show more files</button>
    </div>
    <dialog class="file-review" id="file-review" aria-labelledby="file-question"></dialog>`);
  const expanded = new Set(), foldedMatches = new Set(), checked = new Set(), copied = new Set();
  const perPage = 100;
  let project = "", query = "", order = "modifiedAt", descending = true, unfetched = false;
  let tree = false, limit = perPage, generation = 0, visible = [], source = "", groups = [];
  const sum = files => files.reduce((n,f) => n + f.mb, 0);
  const selected = files => files.filter(f => checked.has(f.path));
  const toggle = (set, id) => set.has(id) ? set.delete(id) : set.add(id);
  const names = { java:"Java source", class:"Java class", mph:"COMSOL model", mphbin:"COMSOL geometry",
    json:"JSON", csv:"CSV table", png:"PNG image", gif:"GIF image", log:"Log file", txt:"Text file" };
  function fileType(name) {
    if (!name.includes(".")) return "File";
    const ext = name.split(".").at(-1).toLowerCase();
    return names[ext] || ext.toUpperCase() + " file";
  }

  const columns = { name:"Name", type:"Type", project:"Project", job:"Job", category:"Category", mb:"Size", createdAt:"Created", modifiedAt:"Modified" };
  const sortButtons = {};
  const words = new Intl.Collator("en", { numeric:true, sensitivity:"base" });
  const date = new Intl.DateTimeFormat("sv-SE",{ year:"numeric",month:"2-digit",day:"2-digit" });
  function stamp(value, key) {
    const node = el("time", { class:"file-date " + key, "data-label":columns[key] });
    if (value == null) { node.textContent = "—"; return node; }
    const time = new Date(value * 1000);
    node.dateTime = time.toISOString();
    node.title = columns[key] + " · " + time.toLocaleString();
    node.append(date.format(time), " ", el("span", null, panel.clock(value)));
    return node;
  }
  function compare(a,b) {
    const x = a[order], y = b[order];
    if (x == null || y == null) return Number(x == null) - Number(y == null);
    const diff = typeof x === "number" ? x - y : words.compare(x,y);
    return (descending ? -diff : diff) || words.compare(a.path, b.path);
  }
  function sort(key) {
    descending = order === key ? !descending : ["mb","modifiedAt","createdAt"].includes(key);
    order = key;
    resetScroll();
    display();
  }
  for (const [key, title] of Object.entries(columns)) {
    const head = button(title, "plain col-" + key, () => sort(key));
    head.id = "file-" + (key === "mb" ? "size" : key === "project" ? "sort-project" : key);
    sortButtons[key] = head;
    $("file-head").append(head);
  }
  $("file-head").append(el("span", { class:"reveal-heading", title:"Show in folder" }, icon("reveal")));
  const smallSort = el("select", { id:"file-sort", "aria-label":"Sort files by" },
    Object.entries(columns).map(([value, text]) => new Option(text, value)));
  const direction = button("", "plain", () => sort(order));
  direction.id = "file-direction";
  smallSort.onchange = () => sort(smallSort.value);
  $("file-head").append(el("label", {class:"small-sort"}, "Sort by", smallSort), direction);
  function headings() {
    smallSort.value = order;
    panel.setText(direction, descending ? "↓" : "↑");
    direction.title = descending ? "Sort ascending" : "Sort descending";
    direction.setAttribute("aria-label", direction.title);
    for (const [key,head] of Object.entries(sortButtons)) {
      const active = key === order;
      head.classList.toggle("sorted", active);
      panel.setText(head, columns[key] + (active ? descending ? " ↓" : " ↑" : ""));
      const down = active ? !descending : ["mb","modifiedAt","createdAt"].includes(key);
      head.title = "Sort by " + columns[key].toLowerCase() + (down ? " descending" : " ascending");
    }
    $("as-list").setAttribute("aria-pressed", String(!tree));
    $("as-tree").setAttribute("aria-pressed", String(tree));
    $("file-table").classList.toggle("is-tree",tree);
  }

  function choose(files, on, folder) {
    unfetched = false;
    for (const f of files) {
      for (const path of copied) if (f.path.startsWith(path + "/")) copied.delete(path);
      on ? checked.add(f.path) : checked.delete(f.path);
    }
    if (on && folder) copied.add(folder);
    display();
  }
  function box(node, files) {
    const count = selected(files).length;
    node.checked = count > 0 && count === files.length;
    node.indeterminate = count > 0 && count < files.length;
    node.disabled = !files.length;
  }
  function group(folder, files, path, depth) {
    const first = files[0], root = !depth;
    if (first?.path === path) return { ...first, files, depth };
    return { path, depth, folder, files, name:root ? folder.name : path.split("/").at(-1),
      type:root ? "Job folder" : "Folder", category:root ? "" : first.category,
      job:folder.id, project:folder.project, mb:sum(files),
      createdAt:files.length ? Math.min(...files.map(f=>f.createdAt)) : null,
      modifiedAt:files.length ? Math.max(...files.map(f=>f.modifiedAt)) : null };
  }
  function collect(item, list) {
    const { folder, path, files, depth, leaf } = item;
    item.open = !leaf && (query ? !foldedMatches.has(path) : expanded.has(path));
    list.push(item);
    if (!item.open) return;
    const children = new Map();
    for (const file of files) {
      const child = file.path.split("/").slice(0, depth + 2).join("/");
      if (!children.has(child)) children.set(child, []);
      children.get(child).push(file);
    }
    const next = Array.from(children, ([key, items]) => group(folder, items, key, depth+1));
    for (const child of next.sort(compare)) collect(child,list);
  }
  function row(item) {
    const { path, folder, files, depth, leaf, open, name, type, category, mb, createdAt, modifiedAt } = item;
    const root = !depth && !leaf;
    const tick = el("input", { type:"checkbox", "aria-label":"Select " + path,
      on: { change: e => choose(files, e.target.checked, leaf || query ? null : path) } });
    box(tick,files);
    const label = button("", "file-label", () => {
      if (leaf) choose(files, !tick.checked);
      else { toggle(query ? foldedMatches : expanded, path); display(); }
    });
    label.title = path;
    label.style.setProperty("--depth",depth);
    if (depth) label.append(el("i", { class:"twig" }));
    if (!leaf) {
      label.setAttribute("aria-expanded",String(open));
      label.append(icon("chevron","chevron"));
    }
    label.append(icon(leaf ? "document" : "tofiles", "file-icon"));
    label.append(el(leaf ? "span" : "b",{class:"filename"},name));
    if (!leaf) label.append(el("small",{class:"file-count"},plural(files.length,"file")));
    const reveal = button(icon("reveal"), "file-reveal", () =>
      send({ action:"reveal", folder:folder.id, subpath:path.slice(folder.id.length).replaceAll("/", "\\") }));
    reveal.title = "Show in folder · " + path;
    reveal.setAttribute("aria-label",reveal.title);
    const badge = el("span", { class:"file-category" }, category && el("i",{class:"key"}), categories[category] || "—");
    const projectLink = button(folder.project, "file-owner", () => panel.show("projects",{project:folder.project}));
    projectLink.title = "View " + folder.project + " in Projects";
    const job = el("span", {class:"file-job",title:folder.id + " · " + folder.name}, item.job);
    const classes = ["file-node", root ? "root" : "kind-" + category, tick.checked && "checked", open && "open", leaf && "file-leaf"];
    return el("div", {class:classes.filter(Boolean).join(" "), "data-id":path}, tick, label,
      el("span", {class:"file-type", title:type}, type), projectLink, job, badge,
      el("span", {class:"file-bytes"}, size(mb)), stamp(createdAt,"createdAt"), stamp(modifiedAt,"modifiedAt"), reveal);
  }

  function display() {
    headings();
    visible = groups.flatMap(g => g.files);
    const sizes = Object.fromEntries(Object.keys(categories).map(key => [key,0]));
    for (const file of visible) sizes[file.category] += file.mb;
    showStorage($("storage"),sizes);
    const list = selected(visible), active = list.some(f => f.folder.open), fresh = list.some(f => f.unfetched);
    box($("file-all"),visible.filter(f => !f.folder.open));
    $("copy-files").disabled = !list.length;
    $("remove-files").disabled = !list.length || active;
    redraw($("file-info"), [list.length, visible.length, groups.length, sum(list)], () => [
      el("b", null, list.length ? plural(list.length,"file") + " selected" : plural(visible.length,"file")),
      el("small", null, list.length ? size(sum(list)) : plural(groups.length,"job folder")),
      list.length ? button("Clear","plain clear",clear) : null,
    ]);
    $("file-note").hidden = !active && !fresh;
    redraw($("file-note"), [active,fresh,unfetched], () => active ? "Files in active jobs can only be copied." : fresh
      ? el("label",null,el("input",{type:"checkbox",checked:unfetched,on:{change:e=>{unfetched=e.target.checked;}}}),"Include uncollected results") : "");
    const rows = [];
    if (tree) {
      const roots = groups.map(({folder,files})=>group(folder,files,folder.id,0));
      for (const root of roots.sort(compare)) collect(root,rows);
    } else {
      const sorted = visible.slice().sort(compare);
      for (const file of sorted.slice(0,limit)) rows.push({...file, depth:0, files:[file]});
    }
    $("more-files").hidden = tree || rows.length >= visible.length;
    const focus = document.activeElement;
    const key = focus?.closest(".file-node")?.dataset.id;
    const cell = focus?.parentElement && Array.from(focus.parentElement.children).indexOf(focus);
    $("file-rows").replaceChildren(...(rows.length ? rows.map(row) : [el("p",{class:"none"},"No matching jobs or files.")]));
    if (key) {
      const same = Array.from($("file-rows").children).find(r=>r.dataset.id === key);
      same?.children[cell]?.focus({preventScroll:true});
    }
  }
  // The simulated engine can update progress four times a second without changing any files.
  async function render() {
    const { folders, projects } = panel.state;
    if (project && !projects.includes(project)) project = "";
    redraw($("file-project"), projects, () => [new Option("All projects", ""), ...projects.map(p => new Option(p,p))]);
    $("file-project").value = project;
    const token = JSON.stringify([folders,project,query,tree]);
    if (source === token) return;
    const request = ++generation;
    const entries = await Promise.all(folders.filter(f => !project || f.project === project).map(async folder => {
      const files = (await window.sampleEngine.files(folder.id)).map(f => {
        const path = [folder.id,f.category,f.name].join("/");
        const name = f.name.split("/").at(-1);
        const subname = f.name.split("/")[0];
        const job = f.name.includes("/") && subname.startsWith(folder.id + ".") ? subname : folder.id;
        return {...f, folder, path, leaf:true, name, project:folder.project, job, type:fileType(name)};
      }).filter(f=>[f.path,f.type,folder.name,folder.project,folder.agent,categories[f.category]].join(" ").toLowerCase().includes(query));
      return {folder,files};
    }));
    if (request !== generation) return;
    source = token;
    groups = entries.filter(g => g.files.length || (tree && !query));
    display();
  }
  function resetScroll() { limit=perPage; $("file-table").scrollTop=0; }
  function clear() { checked.clear(); copied.clear(); unfetched=false; source=""; return render(); }
  function changeMode(value) {
    tree = value;
    resetScroll();
    source = "";
    render();
  }
  $("file-query").before(icon("search"));
  $("as-list").prepend(icon("tojobs"));
  $("as-tree").prepend(icon("tofiles"));
  $("as-list").onclick = () => changeMode(false);
  $("as-tree").onclick = () => changeMode(true);
  $("more-files").onclick = () => { limit += perPage; display(); };
  $("file-all").onchange = e => choose(visible.filter(f => !f.folder.open), e.target.checked);
  $("file-project").onchange = e => { project=e.target.value; resetScroll(); clear(); };
  $("file-query").oninput = e => { query=e.target.value.toLowerCase().trim(); foldedMatches.clear(); resetScroll(); clear(); };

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
    async arrive({ folder, project: focusProject }) {
      expanded.clear();
      foldedMatches.clear();
      project = focusProject || "";
      query = $("file-query").value = "";
      tree = Boolean(folder);
      if (folder) expanded.add(folder);
      resetScroll();
      await clear();
      if (folder) Array.from($("file-rows").children).find(r => r.dataset.id === folder)?.scrollIntoView({block:"center"});
    },
  });
})();
