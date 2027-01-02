/* Keep plot heights independent of the time scale and the RAM strips. */
(function () {
  "use strict";

  const { $ } = panel;
  const queue = panel.page("queue");
  const lanes = $("lanes");
  const key = "queen.dusk.jobHeights";
  const sum = (values) => values.reduce((total, value) => total + value, 0);
  let saved = new Map();
  try {
    saved = new Map(JSON.parse(localStorage.getItem(key)));
  } catch {
    // A local HTML preview may have storage disabled.
  }
  let plots = [], heights = [], minimum = [], budget = 0, drag;

  // Pin short plots first, then divide the remaining space by the original ratios.
  function scale(start, total) {
    const result = [...minimum];
    let free = start.map((_, i) => i);
    while (free.length) {
      const weight = sum(free.map((i) => start[i]));
      const pinned = free.filter((i) => total * start[i] < minimum[i] * weight);
      if (!pinned.length) {
        // Round boundaries so the last plot never absorbs a pile of rounding errors.
        let prefix = 0, edge = 0;
        for (const i of free) {
          prefix += start[i];
          const next = Math.round(total * prefix / weight);
          result[i] = next - edge;
          edge = next;
        }
        break;
      }
      total -= sum(pinned.map((i) => minimum[i]));
      free = free.filter((i) => !pinned.includes(i));
    }
    return result;
  }

  function moved(start, i, delta, linked) {
    const total = sum(start);
    if (!linked) {
      const next = [...start];
      next[i] = Math.max(minimum[i], start[i] + Math.min(delta, budget - total));
      return next;
    }
    if (i === start.length - 1) return scale(start, Math.max(sum(minimum), Math.min(budget, total + delta)));
    const next = [...start];
    const room = start[i + 1] - minimum[i + 1];
    const change = Math.max(minimum[i] - start[i], Math.min(delta, room + budget - total));
    next[i] += change;
    next[i + 1] -= Math.min(change, room);
    return next;
  }

  function paint(next, refresh = false) {
    const total = sum(next);
    plots.forEach((plot, i) => {
      const { resize, divider } = lanes.entries.get(plot.id);
      if (refresh || heights[i] !== next[i]) resize(plot, next[i]);
      const value = next[i];
      divider.setAttribute("aria-label", plot.name + " height");
      divider.setAttribute("aria-valuenow", value);
      divider.setAttribute("aria-valuetext", value + " pixels");
      divider.setAttribute("aria-valuemin", minimum[i]);
      divider.setAttribute("aria-valuemax", value + budget - total);
    });
    heights = next;
  }

  queue.sizeLanes = function (data) {
    if (drag && (plots.length !== data.length || plots.some((plot, i) => plot.id !== data[i].id || plot.rows !== data[i].rows))) {
      release();
    }
    plots = data;
    minimum = plots.map(({ rows }) => Math.max(100, rows * 26));
    const defaults = plots.map(({ id, rows }) => {
      const fields = lanes.entries.get(id).node.querySelectorAll(".mini-gauge").length;
      return Math.max(fields ? 18 + fields * 41 : 104, rows * 34);
    });
    // On small screens the page grows with its contents. Use the viewport in both layouts.
    const top = lanes.getBoundingClientRect().top + scrollY + $("page-queue").scrollTop;
    const controls = $("tools").offsetHeight + $("bulk").offsetHeight;
    const footer = 46; // Card gutters and room below the table.
    const stacked = matchMedia("(max-width: 560px)").matches;
    const labels = stacked ? sum([...lanes.querySelectorAll(".lane-name")].map((node) => node.offsetHeight)) : 0;
    const ram = panel.timeline.showRam ? (stacked ? 39 : 20) : 0;
    const available = Math.floor(innerHeight - top - controls - footer - labels - plots.length * (15 + ram) - 170);
    budget = Math.max(sum(defaults) + 80, available);
    if (drag && sum(drag.start) > budget) release();
    const wanted = drag ? heights : plots.map(({ id }, i) => {
      const pixels = saved.get(id);
      return Number.isSafeInteger(pixels) ? Math.max(minimum[i], pixels) : defaults[i];
    });
    paint(sum(wanted) > budget ? scale(wanted, budget) : wanted, true);
  };

  function save(reset = false) {
    if (reset) saved.clear();
    else plots.forEach(({ id }, i) => saved.set(id, heights[i]));
    try {
      localStorage.setItem(key, JSON.stringify([...saved]));
    } catch {
      // Keep the sizes for this session.
    }
    if (reset) queue.sizeLanes(plots);
  }

  function release() {
    const { divider, pointer } = drag;
    drag = null;
    divider.classList.remove("resizing");
    if (divider.hasPointerCapture(pointer)) divider.releasePointerCapture(pointer);
  }

  function cancel() {
    if (!drag) return;
    release();
    queue.sizeLanes(plots);
  }

  const indexOf = (divider) => plots.findIndex(({ id }) => lanes.entries.get(id).divider === divider);
  lanes.addEventListener("pointerdown", (event) => {
    const divider = event.target.closest(".lane-divider");
    if (!divider || drag || event.button !== 0 || !event.isPrimary) return;
    divider.setPointerCapture(event.pointerId);
    divider.classList.add("resizing");
    drag = { divider, pointer: event.pointerId, y: event.clientY, index: indexOf(divider), start: heights, linked: event.shiftKey };
  });
  lanes.addEventListener("pointermove", (event) => {
    if (event.pointerId !== drag?.pointer) return;
    paint(moved(drag.start, drag.index, Math.round(event.clientY - drag.y), drag.linked));
  });
  lanes.addEventListener("pointerup", (event) => {
    if (event.pointerId !== drag?.pointer) return;
    const changed = heights.some((height, i) => height !== drag.start[i]);
    release();
    if (changed) save();
  });
  function cancelPointer(event) {
    if (event.pointerId === drag?.pointer) cancel();
  }
  lanes.addEventListener("pointercancel", cancelPointer);
  lanes.addEventListener("lostpointercapture", cancelPointer);
  window.addEventListener("blur", cancel);
  window.addEventListener("keydown", (event) => {
    if (event.key === "Escape") cancel();
  });
  lanes.addEventListener("dblclick", (event) => {
    if (event.target.closest(".lane-divider")) save(true);
  });
  lanes.addEventListener("keydown", (event) => {
    const divider = event.target.closest(".lane-divider");
    if (!divider || drag) return;
    const i = indexOf(divider);
    const step = event.key === "Home" ? minimum[i] - heights[i] : event.key === "End" ? budget - sum(heights)
      : event.key === "ArrowDown" ? 8 : event.key === "ArrowUp" ? -8 : 0;
    if (!step) return;
    event.preventDefault();
    const next = moved(heights, i, step, event.shiftKey);
    if (next.every((height, i) => height === heights[i])) return;
    paint(next);
    save();
  });
})();
