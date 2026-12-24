/* Priority changes and moving rows in the waiting list. */
(function () {
  "use strict";

  const { $, el, send, PRIORITY, placeNear } = panel;
  const queue = panel.page("queue");
  const rows = $("rows");
  const list = $("list");
  const line = $("drop-line");
  const drop = $("drop");
  const warning = "Cutoff may interrupt lower-priority jobs.";
  const ids = (entry) => entry.waiting.map((j) => j.id);
  const entryOf = (node) => queue.waitingRows.get(node.closest(".row").dataset.id);
  queue.moving = [];

  const showPriority = (node) => panel.showPriority(entryOf(node), node);

  // The two halves of a boundary give the same position but different priorities.
  function move(entry, target, before) {
    const place = before ? { before: target.waiting[0].id } : { after: target.waiting.at(-1).id };
    return { action: "move", jobs: ids(entry), ...place, priority: target.priority };
  }

  rows.addEventListener("keydown", async (event) => {
    const grip = event.target.closest(".grip");
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!grip || !step) return;
    event.preventDefault();
    const entry = entryOf(grip);
    const target = [...queue.waitingRows.values()][entry.place - 1 + step];
    if (!target) return;
    await send(move(entry, target, step < 0));
    grip.focus();
  });

  // ------------------------------------------------------------------ dragging

  rows.addEventListener("pointerdown", (event) => {
    const grip = event.target.closest(".grip");
    if (!grip || event.button !== 0 || !event.isPrimary) return;
    const entry = entryOf(grip);
    let preview = null;
    let command = null;
    let frame = 0;
    let moving = false;

    async function aim(e) {
      const row = document.elementFromPoint(e.clientX, e.clientY)?.closest("#rows > .row");
      if (!row || row === grip.closest(".row")) {
        line.hidden = drop.hidden = true;
        preview = command = null;
        return;
      }
      const box = row.getBoundingClientRect();
      const before = e.clientY < box.top + box.height / 2;
      const target = move(entry, entryOf(row), before);
      line.hidden = false;
      line.style.cssText = `left:${box.left}px;width:${box.width}px;top:${(before ? box.top : box.bottom) - 1}px`;
      if (JSON.stringify(preview) !== JSON.stringify(target)) {
        preview = target;
        command = null;
        const result = await window.sampleEngine.preview(target);
        if (preview !== target) return;
        const after = result.jobs?.[target.jobs[0]];
        if (result.ok && result.changed && after) command = target;
        const text = !result.ok || !after ? result.message : !result.changed ? "No change"
          : `${PRIORITY[after.priority]} · Place ${after.place}`;
        drop.hidden = false;
        drop.replaceChildren(el("b", null, entry.name), el("span", null, text));
        if (command?.priority === "cutoff") drop.append(el("small", null, warning));
      }
      placeNear(drop, e.clientX, e.clientY);
    }

    function scroll(e) {
      const box = list.getBoundingClientRect();
      if (e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom) return;
      const speed = e.clientY < box.top + 44 ? -5 : e.clientY > box.bottom - 16 ? 5 : 0;
      const last = list.scrollTop;
      list.scrollTop += speed;
      if (last === list.scrollTop) return;
      aim(e);
      frame = requestAnimationFrame(() => scroll(e));
    }

    function onMove(e) {
      if (!moving && Math.hypot(e.clientX - event.clientX, e.clientY - event.clientY) < 5) return;
      if (!moving) {
        moving = true;
        queue.moving = ids(entry);
        document.body.classList.add("dragging");
      }
      cancelAnimationFrame(frame);
      aim(e);
      frame = requestAnimationFrame(() => scroll(e));
    }

    function finish(e) {
      cancelAnimationFrame(frame);
      grip.removeEventListener("pointermove", onMove);
      grip.removeEventListener("pointerup", finish);
      grip.removeEventListener("lostpointercapture", finish);
      removeEventListener("keydown", onKey, true);
      if (!moving) return;
      document.body.classList.remove("dragging");
      queue.moving = [];
      // Ignore the click following a drag so it cannot open the priority menu.
      if (e.type === "pointerup") {
        const swallow = (click) => { click.stopPropagation(); click.preventDefault(); };
        grip.addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => grip.removeEventListener("click", swallow, true), 0);
        aim(e);
        if (command) send(command);
      } else if (grip.hasPointerCapture(event.pointerId)) grip.releasePointerCapture(event.pointerId);
      line.hidden = drop.hidden = true;
      preview = null;
      queue.light(null);
    }

    function onKey(e) {
      if (e.key === "Escape") {
        e.preventDefault();
        finish(e);
      }
    }

    grip.setPointerCapture(event.pointerId);
    grip.addEventListener("pointermove", onMove);
    grip.addEventListener("pointerup", finish);
    grip.addEventListener("lostpointercapture", finish);
    addEventListener("keydown", onKey, true);
  });

  queue.showPriority = showPriority;
})();
