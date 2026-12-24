import type { PointerEvent as Press } from "react";
import type { QueueIntent } from "../shared/contract";
import { act } from "../shared/jobAction";

type Move = Extract<QueueIntent, { dragRow: unknown }>["dragRow"];
let cancel: (() => void) | undefined;

export function cancelGesture() {
  cancel?.();
}

/** Highlight matching parts of the schedule without drawing the whole list on every hover. */
export function highlight(target: EventTarget | null) {
  if (cancel) return;
  const node = target instanceof Element ? target : null;
  const entry = node?.closest<HTMLElement>("[data-entry]")?.dataset.entry;
  const run = node?.closest<HTMLElement>("[data-run]")?.dataset.run;
  document.querySelectorAll("#queue [data-lit]").forEach((item) => item.removeAttribute("data-lit"));
  if (!entry) return;
  const row = `.row[data-entry="${CSS.escape(entry)}"]`;
  const clips = run ? `[data-run="${CSS.escape(run)}"]` : `.clip[data-entry="${CSS.escape(entry)}"]`;
  document.querySelectorAll(`${row}, ${clips}`).forEach((item) => item.setAttribute("data-lit", ""));
}

function aim({ clientX, clientY }: PointerEvent, id: string, line: HTMLElement): Move | null {
  line.hidden = true;
  const row = document.elementFromPoint(clientX, clientY)?.closest<HTMLElement>('#list .row[data-movable="true"]');
  const anchor = row?.dataset.entry;
  if (!row || !anchor || anchor === id) return null;
  const box = row.getBoundingClientRect();
  const after = clientY >= box.top + box.height / 2;
  line.hidden = false;
  line.style.left = `${box.left}px`;
  line.style.top = `${(after ? box.bottom : box.top) - 1}px`;
  line.style.width = `${box.width}px`;
  return { id, anchor, after };
}

function scrollList(list: HTMLElement, x: number, y: number) {
  const box = list.getBoundingClientRect();
  if (x < box.left || x > box.right || y < box.top || y > box.bottom) return false;
  // The sticky header takes up the first 28 pixels.
  const speed = y < box.top + 44 ? -5 : y > box.bottom - 16 ? 5 : 0;
  if (!speed) return false;
  const previous = list.scrollTop;
  list.scrollTop += speed;
  return previous !== list.scrollTop;
}

export function dragRow(press: Press<HTMLButtonElement>, id: string) {
  if (cancel || press.button !== 0 || !press.isPrimary) return;
  const page = press.currentTarget.closest<HTMLElement>("#queue")!;
  const list = press.currentTarget.closest<HTMLElement>("#list")!;
  const marker = document.getElementById("drop-line")!;
  const tip = document.getElementById("drop")!;
  const listeners = new AbortController();
  const options = { capture: true, signal: listeners.signal };
  const { pointerId, clientX, clientY } = press;
  let moving = false;
  let last: Move | null = null;
  let frame = 0;
  const prevent = (event: Event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const finish = (event?: PointerEvent) => {
    if (event && event.pointerId !== pointerId) return;
    cancelAnimationFrame(frame);
    listeners.abort();
    cancel = undefined;
    if (!moving) return;
    // The pointer, the last request and the preview on screen must refer to the same move.
    const target = event && aim(event, id, marker);
    const shown = tip.dataset;
    const drop = target && target.anchor === last?.anchor && target.after === last.after
      && shown.ready === "true" && shown.id === id && shown.anchor === target.anchor && shown.after === String(target.after);
    act(drop ? "drop" : "cancelDrag");
    page.classList.remove("dragging");
    marker.hidden = true;
    highlight(null);
    // After Escape leave pointer capture on the page until release, so the pressed button gets no click.
    if (event) {
      window.addEventListener("click", prevent, { capture: true, once: true });
      setTimeout(() => window.removeEventListener("click", prevent, true), 0);
    }
  };
  const abort = () => finish();
  cancel = abort;
  window.addEventListener("pointermove", (event) => {
    if (event.pointerId !== pointerId) return;
    if (!moving) {
      if (Math.hypot(event.clientX - clientX, event.clientY - clientY) < 5) return;
      moving = true;
      page.setPointerCapture(pointerId);
      page.classList.add("dragging");
    }
    prevent(event);
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(function update() {
      const { clientX: x, clientY: y } = event;
      if (scrollList(list, x, y)) frame = requestAnimationFrame(update);
      tip.style.left = `${Math.max(8, Math.min(x + 16, innerWidth - 348))}px`;
      tip.style.top = `${Math.max(8, Math.min(y + 18, innerHeight - 200))}px`;
      const move = aim(event, id, marker);
      if (move?.anchor !== last?.anchor || move?.after !== last?.after) {
        last = move;
        act(move ? { dragRow: move } : "cancelDrag");
      }
    });
  }, options);
  window.addEventListener("pointerup", finish, options);
  window.addEventListener("pointercancel", (event) => {
    if (event.pointerId === pointerId) abort();
  }, options);
  page.addEventListener("lostpointercapture", (event) => {
    if (event.target === page && event.pointerId === pointerId) abort();
  }, options);
  window.addEventListener("blur", abort, options);
  window.addEventListener("resize", abort, options);
  window.addEventListener("keydown", (event) => {
    prevent(event);
    if (event.key === "Escape") abort();
  }, options);
  window.addEventListener("click", prevent, options);
  window.addEventListener("pointerdown", prevent, options);
}
