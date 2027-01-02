import { memo, useLayoutEffect, useRef } from "react";
import type { Clip } from "../shared/contract";
import { act } from "../shared/jobAction";
import { highlight } from "./drag";
import { useRunMenu } from "./useJobMenu";
import { drawRuns } from "./drawRuns";

export type RunRect = { clip: Clip; left: number; top: number; width: number; height: number };

// Canvas fallback content stays keyboard and screen-reader accessible without a layout
// box per interval. Only the geometry changes during most zoom and pan updates.
const RunTarget = memo(function RunTarget({ id, entry, about, picked }: {
  id: string; entry: string; about: string; picked: boolean;
}) {
  return <button type="button" className="clip actual" data-run={id} data-entry={entry}
    aria-label={about} aria-pressed={picked} onClick={() => act({ open: { id } })} />;
});

export function CompactRuns({ boxes, width }: { boxes: RunRect[]; width: number }) {
  const surface = useRef<HTMLCanvasElement>(null);
  const pointer = useRef<{ x: number; y: number } | null>(null);
  const { show, menu } = useRunMenu();

  useLayoutEffect(() => {
    const canvas = surface.current!;
    const grid = canvas.parentElement!;
    const events = new AbortController();
    const { signal } = events;
    const buttons = canvas.children;
    const paint = () => drawRuns(canvas, boxes, width);
    // The queue, running percentages and history share the same highlight handling.
    const observer = new MutationObserver(paint);
    function watchScale() {
      const scale = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
      scale.addEventListener("change", () => { paint(); watchScale(); }, { signal, once: true });
    }
    watchScale();

    function hit(x: number, y: number) {
      for (let i = boxes.length - 1; i >= 0; i--) {
        const b = boxes[i]!;
        if (x >= b.left && x < b.left + b.width && y >= b.top && y < b.top + b.height) return i;
      }
      return -1;
    }
    let current = -1;
    const leave = () => {
      if (current < 0) return;
      current = -1;
      grid.removeAttribute("title");
      grid.removeAttribute("data-hit");
    };
    const hover = (x: number, y: number) => {
      const index = hit(x, y);
      if (index === current) return;
      leave();
      highlight(buttons.item(index));
      if (index < 0) return;
      current = index;
      grid.title = boxes[index]!.clip.about;
      grid.dataset.hit = "";
    };
    // A live tick or wheel step can move a different run under a stationary pointer.
    if (pointer.current) {
      const { x, y } = pointer.current;
      if (hit(x, y) < 0) highlight(null);
      else hover(x, y);
    }
    paint();
    observer.observe(canvas, { subtree: true, attributeFilter: ["data-lit"] });
    grid.addEventListener("pointermove", event => {
      if (event.target !== grid) {
        pointer.current = null;
        leave();
        return;
      }
      pointer.current = { x: event.offsetX, y: event.offsetY };
      hover(event.offsetX, event.offsetY);
    }, { signal });
    grid.addEventListener("pointerleave", () => {
      if (current >= 0) highlight(null);
      pointer.current = null;
      leave();
    }, { signal });
    grid.addEventListener("click", event => {
      if (event.target !== grid) return;
      const target = buttons.item(hit(event.offsetX, event.offsetY));
      if (target instanceof HTMLButtonElement) {
        target.focus({ preventScroll: true });
        target.click();
      }
    }, { signal });
    grid.addEventListener("contextmenu", event => {
      if (event.target !== grid) return;
      const box = boxes[hit(event.offsetX, event.offsetY)];
      if (!box) return;
      event.preventDefault();
      show(box.clip.job, box.clip.menu, event.clientX, event.clientY);
    }, { signal });
    return () => { leave(); observer.disconnect(); events.abort(); };
  }, [boxes, width, show]);

  return <>
    <canvas className="run-surface" ref={surface} onKeyDown={event => {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      const box = boxes[Array.prototype.indexOf.call(event.currentTarget.children, event.target)];
      if (!box) return;
      event.preventDefault();
      const rect = event.currentTarget.getBoundingClientRect();
      show(box.clip.job, box.clip.menu, rect.left + box.left, rect.top + box.top + box.height);
    }}>
      {boxes.map(({ clip }) => <RunTarget key={clip.key} id={clip.job} entry={clip.entry}
        about={clip.about} picked={clip.picked} />)}
    </canvas>
    {menu}
  </>;
}
