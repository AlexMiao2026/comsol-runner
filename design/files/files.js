/* Files: every job or batch is one folder, and every folder sorts its files into the same five kinds.
 * Tick folders, choose kinds, delete. What will go is marked in the table before. */
(function () {
  "use strict";

  const { $, el, icon, button, setText, redraw, keyed, plural, gb, moment, send } = panel;
  const KINDS = [
    ["original", "Original", "scripts, models, input"],
    ["results", "Results", "tables and pictures"],
    ["model", "Solved models", ".mph with the solution"],
    ["logs", "Logs", "of COMSOL and the runner"],
    ["other", "Other", "recovery, temporary"],
  ];
  const page = panel.addPage("files", "Files", `
    <div class="summary">
      <p class="headline" id="files-total"></p>
      <input type="search" id="folder-text" placeholder="Find a folder" aria-label="Find folders by name, project or agent">
      <select id="folder-project" aria-label="Project"></select>
    </div>
    <div id="shares" aria-hidden="true"></div>
    <div class="table" id="folder-table" role="table" aria-label="Folders">
      <div class="cells head" role="row">
        <div class="c-tick" role="columnheader"><input type="checkbox" id="tick-folders" aria-label="Tick all folders shown"></div>
        <div class="c-name" role="columnheader"><button type="button" id="by-time"></button></div>
        <div id="kind-heads" role="presentation"></div>
      </div>
      <div id="folders" role="rowgroup"></div>
      <p class="none" id="no-folders" hidden>No folder matches.</p>
    </div>
    <div id="cleaning"></div>`);

  const view = {
    folder: null, // id of the open folder
    folders: new Set(), // ids of ticked folders
    kinds: new Set(), // of files to delete
  };
  const filter = { text: "", project: "", sort: "time" };
  const inside = new Map(); // files of the open folder, by folder id

  const fileSize = (mb) => (mb <= 0 ? "0 KB" : mb * 1024 < 999.5 ? `${Math.max(1, Math.round(mb * 1024))} KB` : mb < 9.95 ? `${mb.toFixed(1)} MB` : mb < 999.5 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(1)} GB`);
  const sumOf = (folder) => KINDS.reduce((sum, [kind]) => sum + folder.sizes[kind], 0);
  const totalOf = (folders, kind) => folders.reduce((sum, f) => sum + f.sizes[kind], 0);
  const toggle = (set, id) => (set.has(id) ? set.delete(id) : set.add(id));

  // ------------------------------------------------------------------ the page

  function shownFolders() {
    const { folders } = panel.state;
    const words = filter.text.split(/\s+/).filter(Boolean);
    const shown = folders.filter((f) => (!filter.project || f.project === filter.project)
      && words.every((word) => `${f.id} ${f.name} ${f.project} ${f.agent}`.toLowerCase().includes(word)));
    const value = filter.sort === "time" ? (f) => f.endedAt || 0 : filter.sort === "all" ? sumOf : (f) => f.sizes[filter.sort];
    return shown.sort((a, b) => a.open - b.open || value(b) - value(a));
  }

  function drawFiles() {
    const { folders, machines, projects } = panel.state;
    const shown = shownFolders();
    for (const id of view.folders) if (!folders.some((f) => f.id === id && !f.open)) view.folders.delete(id);

    const all = folders.reduce((sum, f) => sum + sumOf(f), 0);
    redraw($("files-total"), [folders.length, fileSize(all), Math.round(machines[0].disk)], () => [el("b", null, fileSize(all)), ` in ${plural(folders.length, "folder")}`, el("span", null, `${gb(machines[0].disk)} free on ${machines[0].name}`)]);
    redraw($("folder-project"), projects, () => [new Option("All projects", ""), ...projects.map((p) => new Option(p, p))]);
    if ($("folder-project").value !== filter.project) $("folder-project").value = filter.project;

    /* All files by kind. The part that would be deleted is red. */
    const goes = (kind) => (view.kinds.has(kind) ? totalOf(shown.filter((f) => view.folders.has(f.id)), kind) : 0);
    const width = $("shares").clientWidth;
    redraw($("shares"), [width, KINDS.map(([kind]) => [Math.round(totalOf(shown, kind)), Math.round(goes(kind))])], () => {
      const whole = shown.reduce((sum, f) => sum + sumOf(f), 0) || 1;
      return KINDS.map(([kind, name]) => {
        const mb = totalOf(shown, kind);
        const share = (mb / whole) * 100;
        return el("i", { class: `kind-${kind}`, style: `flex-grow:${Math.max(share, 0.15)}`, title: `${name}: ${fileSize(mb)}` },
          el("i", { class: "goes", style: `width:${mb ? (goes(kind) / mb) * 100 : 0}%` }), (share / 100) * width > (name.length + 5) * 8 ? el("span", null, `${name} ${Math.round(share)}%`) : "");
      });
    });

    redraw($("kind-heads"), [filter.sort, KINDS.map(([kind]) => fileSize(totalOf(shown, kind)))], () => [
      ...KINDS.map(([kind, name, what]) => heading(kind, name, what, fileSize(totalOf(shown, kind)))),
      heading("all", "All", "", fileSize(shown.reduce((sum, f) => sum + sumOf(f), 0))),
    ]);
    setText($("by-time"), filter.sort === "time" ? "Folder, newest first" : "Folder");
    $("by-time").setAttribute("aria-pressed", String(filter.sort === "time"));

    const most = Math.max(1, ...shown.flatMap((f) => KINDS.map(([kind]) => f.sizes[kind])));
    const ended = shown.filter((f) => !f.open).length;
    const rows = shown.map((folder) => ({ folder, most }));
    if (ended < shown.length) rows.splice(ended, 0, { note: "Not finished yet, these stay as they are" });
    keyed($("folders"), rows, ({ folder }) => (folder ? folder.id : "note"), (row) => (row.folder ? makeFolder(row) : makeNote(row)));
    $("no-folders").hidden = shown.length > 0;
    drawCleaning(shown);
  }

  function heading(kind, name, what, size) {
    const node = button("", "", () => { filter.sort = kind; panel.draw(); });
    node.append(el("i", { class: `key kind-${kind}` }), el("b", null, name), el("small", null, size));
    node.title = what ? `${name}: ${what}. Click to put the largest first.` : "Click to put the largest first.";
    node.setAttribute("aria-pressed", String(filter.sort === kind));
    return el("div", { role: "columnheader", class: kind === "all" ? "c-all" : "" }, node);
  }

  // ------------------------------------------------------------------ one folder

  const makeNote = ({ note }) => ({ node: el("p", { class: "part-note" }, note), update() {} });

  function makeFolder({ folder: { id } }) {
    const tick = el("input", { type: "checkbox", on: { change: () => { toggle(view.folders, id); panel.draw(); } } });
    const title = el("b");
    const sub = el("small");
    const opener = el("button", { type: "button", class: "name", on: { click: () => openFolder(id) } }, icon("folder", "folder"), title, sub);
    const cells = KINDS.map(([kind]) => {
      const text = el("span");
      const bar = el("i", { class: `kind-${kind}` });
      return { kind, text, bar, node: el("div", { class: "size", role: "cell" }, text, el("span", { class: "meter" }, bar)) };
    });
    const all = el("div", { class: "c-all", role: "cell" });
    const files = el("div", { class: "inside" });
    const node = el("div", { class: "row", role: "row", "data-id": id }, el("div", {
      class: "cells", on: { click: (event) => { if (!event.target.closest("button, input")) openFolder(id); } },
    }, el("div", { class: "c-tick", role: "cell" }, tick), el("div", { class: "c-name", role: "cell" }, opener), cells.map((c) => c.node), all), files);

    return {
      node,
      update({ folder, most }) {
        const isOpen = view.folder === id;
        const ticked = view.folders.has(id);
        node.className = ["row", isOpen ? "opened" : "", ticked ? "ticked" : ""].filter(Boolean).join(" ");
        tick.checked = ticked;
        tick.disabled = folder.open;
        tick.title = folder.open ? "Can be cleaned when the job has ended" : "";
        tick.setAttribute("aria-label", `Tick ${id}, ${folder.name}`);
        opener.setAttribute("aria-expanded", String(isOpen));
        setText(title, folder.name);
        setText(sub, [id, folder.runs > 1 ? plural(folder.runs, "run") : "", folder.project, folder.open ? "" : moment(folder.endedAt)].filter(Boolean).join(" · "));
        for (const { kind, text, bar, node: cell } of cells) {
          const mb = folder.sizes[kind];
          setText(text, mb > 0 ? fileSize(mb) : "–");
          bar.style.width = `${(mb / most) * 100}%`;
          cell.className = ["size", mb > 0 ? "" : "nil", ticked && view.kinds.has(kind) && mb > 0 ? "goes" : ""].filter(Boolean).join(" ");
        }
        setText(all, fileSize(sumOf(folder)));
        files.hidden = !isOpen;
        if (isOpen) redraw(files, [folder.path, inside.get(id), [...(ticked ? view.kinds : [])]], () => insideOf(folder, ticked));
      },
    };
  }

  async function openFolder(id) {
    view.folder = view.folder === id ? null : id;
    if (view.folder) inside.set(id, await window.sampleEngine.files(id));
    panel.draw();
  }

  /* The files stand in the column of their kind. */
  function insideOf(folder, ticked) {
    const files = inside.get(folder.id) || [];
    return [
      el("div", { class: "path" }, el("code", null, folder.path), button("Open folder", "small", () => send({ action: "reveal", folder: folder.id }))),
      ...KINDS.map(([kind, name]) => {
        const list = files.filter((f) => f.category === kind).sort((a, b) => b.mb - a.mb);
        return el("ul", { class: ticked && view.kinds.has(kind) ? "goes" : "", "aria-label": name }, list.map(({ name: file, mb, times }) => el("li", null, el("span", null, file, times > 1 ? el("small", null, ` ×\u00a0${times}`) : ""), el("small", null, fileSize(mb)))));
      }),
    ];
  }

  // ------------------------------------------------------------------ cleaning

  function drawCleaning(shown) {
    const free = shown.filter((f) => !f.open);
    const ticked = panel.state.folders.filter((f) => view.folders.has(f.id));
    $("tick-folders").checked = free.length > 0 && free.every((f) => view.folders.has(f.id));
    $("tick-folders").indeterminate = ticked.length > 0 && !$("tick-folders").checked;
    $("tick-folders").disabled = !free.length;
    const sizes = KINDS.map(([kind]) => totalOf(ticked, kind));
    const chosen = KINDS.filter(([kind]) => view.kinds.has(kind)).map(([kind]) => kind);
    const goes = chosen.reduce((sum, kind) => sum + totalOf(ticked, kind), 0);
    const fresh = view.kinds.has("results") ? ticked.filter((f) => f.unfetched && f.sizes.results > 0).length : 0;
    redraw($("cleaning"), [ticked.length, sizes.map(fileSize), chosen, fresh], () => (!ticked.length
      ? el("p", null, "Tick folders to clean them. You can then choose which kinds of files go.")
      : [
        el("p", null, el("b", null, `${plural(ticked.length, "folder")} ticked.`), " Delete their"),
        el("div", { class: "kinds", role: "group", "aria-label": "Kinds of files to delete" }, KINDS.map(([kind, name], i) => {
          const node = button("", "kind", () => { toggle(view.kinds, kind); panel.draw(); });
          node.append(el("i", { class: `key kind-${kind}` }), name, el("small", null, sizes[i] > 0 ? fileSize(sizes[i]) : "none"));
          node.setAttribute("aria-pressed", String(view.kinds.has(kind)));
          node.disabled = !(sizes[i] > 0);
          return node;
        })),
        fresh ? el("p", { class: "warn" }, `Results of ${plural(fresh, "folder")} were not copied by an agent yet.`) : "",
        el("div", { class: "end" }, button("Untick all", "plain", () => { view.folders.clear(); panel.draw(); }), deleteButton(ticked, chosen, goes)),
      ]));
  }

  function deleteButton(ticked, categories, mb) {
    const node = button(mb > 0 ? `Delete ${fileSize(mb)}` : "Delete", "danger solid", async () => {
      const result = await send({ action: "clean", folders: ticked.map((f) => f.id), categories });
      if (!result.ok) return;
      view.folders.clear();
      view.kinds.clear();
      if (view.folder) inside.set(view.folder, await window.sampleEngine.files(view.folder));
      panel.draw();
    });
    node.disabled = !(mb > 0);
    return node;
  }

  // ------------------------------------------------------------------ start

  $("tick-folders").addEventListener("change", (e) => {
    view.folders = new Set(e.target.checked ? shownFolders().filter((f) => !f.open).map((f) => f.id) : []);
    panel.draw();
  });
  $("by-time").addEventListener("click", () => { filter.sort = "time"; panel.draw(); });
  $("folder-text").addEventListener("input", (e) => { filter.text = e.target.value.trim().toLowerCase(); panel.draw(); });
  $("folder-project").addEventListener("change", (e) => { filter.project = e.target.value; panel.draw(); });

  Object.assign(page, {
    draw: drawFiles,
    /* The page Queue leads here with the folder of a job. */
    async arrive({ folder: id }) {
      Object.assign(filter, { text: "", project: "" });
      $("folder-text").value = "";
      view.folder = null;
      await openFolder(id);
      const row = $("folders").querySelector(`[data-id="${id}"]`);
      if (row) row.scrollIntoView({ block: "center" });
    },
  });
})();
