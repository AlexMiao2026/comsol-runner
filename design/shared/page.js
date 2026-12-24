/* Helpers to build and renew parts of a page. */
window.panel = (function () {
  "use strict";

  const $ = (id) => document.getElementById(id);

  function fill(node, props, children) {
    for (const [key, value] of Object.entries(props || {})) {
      if (key === "on") Object.entries(value).forEach(([type, run]) => node.addEventListener(type, run));
      else if (key === "class") node.setAttribute("class", value);
      else if (key in node && !key.startsWith("aria") && !(node instanceof SVGElement)) node[key] = value;
      else node.setAttribute(key, value);
    }
    node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== ""));
    return node;
  }

  const el = (tag, props, ...children) => fill(document.createElement(tag), props, children);
  const svg = (tag, props, ...children) => fill(document.createElementNS("http://www.w3.org/2000/svg", tag), props, children);
  const button = (label, className, run) => el("button", { type: "button", class: className || "", on: { click: run } }, label);

  const SHAPES = {
    windows: "M1.5 2.5h13v8.5h-13zM8 11v2.5M5 13.5h6",
    mac: "M3 3h10v7.5H3zM1 13h14",
    linux: "M4.5 1.5h7v13h-7zM6.5 4h3M6.5 6.5h3M8 11.5v.6",
    folder: "M1.5 3.5h4.7l1.6 2h6.7v8h-13z",
    search: "M11 6.5a4.5 4.5 0 1 1-9 0 4.5 4.5 0 1 1 9 0M10 10l4 4",
    compress: "M1 4l3 4-3 4M15 4l-3 4 3 4M6 14l4-12",
    running: "M5 3.5v9l7-4.5z",
    waiting: "M14.5 8a6.5 6.5 0 1 1-13 0 6.5 6.5 0 1 1 13 0M8 4v4l3 2",
    done: "M3 8.5l3.2 3.2L13 4.8",
    failed: "M4 4l8 8M12 4l-8 8",
    stopped: "M4.5 4.5h7v7h-7z",
    paused: "M5.5 3.5v9M10.5 3.5v9",
    again: "M12.6 5.4A5.3 5.3 0 1 0 13.3 9M12.9 2.4v3.3H9.6",
    remove: "M4 4l8 8M12 4l-8 8",
    chevron: "M6 3.5L10.5 8 6 12.5",
  };
  const icon = (shape, className) => svg("svg", { class: `icon ${className || ""}`, viewBox: "0 0 16 16", "aria-hidden": "true" }, svg("path", { d: SHAPES[shape] }));
  const machineIcon = (machine) => icon(/windows/i.test(machine.system) ? "windows" : /mac/i.test(machine.system) ? "mac" : "linux");

  function setText(node, text) {
    if (node.textContent !== text) node.textContent = text;
  }

  /* Rebuild a part of the page only when `key` has changed. */
  function redraw(node, key, make) {
    const text = JSON.stringify(key);
    if (node.drawn === text) return;
    node.drawn = text;
    node.replaceChildren(...[make()].flat().filter(Boolean));
  }

  /* Keep one entry on the page for each item, in the order of the items. `make(item)` returns
   * { node, update(item) }, so a field that is being used stays the same field. */
  function keyed(parent, items, keyOf, make) {
    const before = parent.entries || new Map();
    const keys = new Set(items.map(keyOf));
    for (const [key, { node }] of before) if (!keys.has(key)) node.remove();
    parent.entries = new Map();
    let next = parent.firstElementChild;
    for (const item of items) {
      const key = keyOf(item);
      const entry = before.get(key) || make(item);
      parent.entries.set(key, entry);
      entry.update(item);
      if (entry.node === next) next = next.nextElementSibling;
      else parent.insertBefore(entry.node, next);
    }
  }

  return { $, el, svg, button, icon, machineIcon, setText, redraw, keyed };
})();
