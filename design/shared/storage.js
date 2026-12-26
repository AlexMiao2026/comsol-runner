(function () {
  "use strict";
  const { el, redraw } = panel;
  function size(mb) {
    const kb = mb * 1024;
    if (kb < 1) return Math.round(kb * 1024) + " B";
    if (kb < 999.5) return Math.round(kb * 10) / 10 + " KB";
    return mb >= 1024 ? (mb / 1024).toFixed(1) + " GB" : mb.toFixed(1) + " MB";
  }
  const categories = {
    original: "Originals", results: "Results", model: "Solved models", logs: "Logs", other: "Other"
  };
  function showStorage(target, sizes) {
    const total = Object.values(sizes).reduce((sum, mb) => sum + mb, 0);
    const buckets = Object.entries(categories).map(([key, name]) => ({
      key, name, mb: sizes[key] || 0
    }));
    redraw(target, buckets, () => {
      const bar = el("div", { class: "storage-track", "aria-hidden": "true" });
      const legend = el("div", { class: "storage-labels" });
      for (const { name, key, mb } of buckets) {
        const group = "kind-" + key;
        if (mb) bar.append(el("i", { class: group, title: name + " · " + size(mb), style: "flex:" + mb + " 1 0" }));
        legend.append(el("span", { class: group }, el("i", { class: "key" }), name, el("b", null, size(mb))));
      }
      return [el("div", { class: "storage-heading" }, el("h3", null, "Storage by category"), el("b", null, size(total))), bar, legend];
    });
  }
  function storageTotals(folders) {
    return Object.fromEntries(Object.keys(categories).map(key =>
      [key, folders.reduce((sum, folder) => sum + folder.sizes[key], 0)]));
  }
  Object.assign(panel, { size, categories, showStorage, storageTotals });
})();
