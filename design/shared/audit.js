// Measure in the preview. Local files can have different origins even in the same folder.
(function () {
  "use strict";
  if (parent === window || location.search !== "?audit") return;

  const root = document.documentElement;
  let pages, pending;
  function inspect() {
    const issues = [];
    for (const element of [root, document.body, document.querySelector(".workspace"), document.querySelector("main")]) {
      const dx = element.scrollWidth - element.clientWidth;
      const dy = element.scrollHeight - element.clientHeight;
      if (dx > 1 || dy > 1) issues.push(`${element.className || element.localName} overflow · ${dx} × ${dy} px`);
    }
    for (const element of document.querySelectorAll(".rail *, .page:not([hidden]) *, dialog[open] *")) {
      if (!element.clientWidth || !element.clientHeight || element.closest("svg")) continue;
      const label = Array.from(element.childNodes).filter(node => node.nodeType === Node.TEXT_NODE)
        .map(node => node.textContent.trim()).join(" ").trim() || element.placeholder;
      if (!label) continue;
      const style = getComputedStyle(element);
      if (style.visibility !== "visible") continue;
      const clipped = element.scrollWidth - element.clientWidth;
      const text = label.slice(0, 64);
      if (parseFloat(style.fontSize) < 11) issues.push(`${style.fontSize} text · ${text}`);
      if (clipped > 1 && ["hidden", "clip"].includes(style.overflowX)) issues.push(`${clipped} px clipped · ${text}`);
    }
    const current = document.querySelector('nav [aria-current="page"]').id.slice(3);
    parent.postMessage({ type: "report", current, look: root.dataset.theme, w: innerWidth, h: innerHeight, issues }, "*");
  }

  function schedule() {
    cancelAnimationFrame(pending);
    pending = requestAnimationFrame(inspect);
  }
  addEventListener("message", event => {
    if (!pages || event.source !== parent || event.data?.type !== "review") return;
    const { theme, target } = event.data;
    root.dataset.theme = theme === "light" ? "light" : "dark";
    if (pages.has(target)) panel.show(target);
    schedule();
  });
  addEventListener("pagechange", () => {
    if (!pages) {
      pages = new Map(Array.from(document.querySelectorAll("nav button"), tab => [tab.id.slice(3), tab.title]));
      parent.postMessage({ type: "ready", pages: [...pages] }, "*");
    } else schedule();
  });
})();
