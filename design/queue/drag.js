/* Moving waiting jobs with the mouse, in the list. */
(function () {
  "use strict";

  const { $, el, isWaiting, send } = panel;
  const queue = panel.page("queue");

  queue.moving = [];

  /* Put a floating box beside a point, inside the window. */
  function placeNear(box, x, y) {
    const size = box.getBoundingClientRect();
    box.style.left = `${Math.max(8, x + 16 + size.width < innerWidth ? x + 16 : x - size.width - 16)}px`;
    box.style.top = `${Math.max(8, Math.min(innerHeight - size.height - 8, y + 18))}px`;
  }

  // ------------------------------------------------------------------ dragging

  function drag(event, { title, jobs, aim, end }) {
    const from = { x: event.clientX, y: event.clientY };
    const before = new Map(panel.state.jobs.filter(isWaiting).map((j) => [j.id, j]));
    let asked = "";
    let turn = 0;
    let drop = null;
    let moving = false;

    async function ask(target) {
      const mine = ++turn;
      drop = null;
      const { command } = target;
      const result = await window.sampleEngine.preview(command);
      if (mine !== turn) return;
      drop = result.ok && result.changed ? command : null;
      const after = result.jobs?.[jobs[0]];
      const was = before.get(jobs[0]);
      const text = !result.ok || !after ? result.message : !result.changed ? "No change"
        : "Place " + after.place + (after.priority !== was.priority ? ", priority becomes " + after.priority : "");
      $("drop").hidden = false;
      $("drop").replaceChildren(el("b", null, title), el("span", null, text));
      panel.draw();
    }

    function onMove(e) {
      if (!moving && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 5) return;
      if (!moving) {
        moving = true;
        queue.moving = jobs;
        document.body.classList.add("dragging");
      }
      e.preventDefault();
      const target = aim(e);
      const key = JSON.stringify(target);
      if (key !== asked) {
        asked = key;
        if (target) ask(target);
        else cancelPreview();
      }
      placeNear($("drop"), e.clientX, e.clientY);
    }

    function cancelPreview() {
      turn += 1;
      drop = null;
      $("drop").hidden = true;
      panel.draw();
    }

    async function finish(e) {
      removeEventListener("pointermove", onMove);
      removeEventListener("pointerup", finish);
      removeEventListener("pointercancel", finish);
      removeEventListener("keydown", onKey, true);
      document.body.classList.remove("dragging");
      queue.moving = [];
      const command = moving && e.type === "pointerup" && JSON.stringify(aim(e)) === asked ? drop : null;
      if (moving) {
        // The click that follows a drag must not open the job.
        const swallow = (click) => { click.stopPropagation(); click.preventDefault(); };
        addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => removeEventListener("click", swallow, true), 0);
      }
      if (end) end();
      if (command) await send(command);
      cancelPreview();
    }

    function onKey(e) {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      finish(e);
    }

    addEventListener("pointermove", onMove);
    addEventListener("pointerup", finish);
    addEventListener("pointercancel", finish);
    addEventListener("keydown", onKey, true);
  }

  queue.drag = drag;
})();
