import { useEffect, useRef } from "react";
import { act } from "../shared/jobAction";
import { useWidth } from "../shared/useWidth";

type Drag = {
  pointer: number;
  x: number;
  start: number;
  width: number;
  offset: number;
  sent: boolean;
  frame: number;
};

export function axisKey(event: React.KeyboardEvent) {
  if (event.ctrlKey || event.altKey || event.metaKey) return;
  switch (event.key) {
    case "End": act("live"); break;
    case "+": case "=": case "-": act({ wheel: { at: 0.5, inward: event.key !== "-" } }); break;
    case "ArrowLeft": case "ArrowRight":
      act({ dragTimeline: { start: 0.5, offset: event.key === "ArrowLeft" ? 0.25 : -0.25 } });
      break;
    default: return;
  }
  event.preventDefault();
}

/** Use the ruler's width for all lanes, excluding the progress and Next up columns. */
export function useTimelineInput() {
  const tracks = useRef<HTMLDivElement>(null);
  const [axis, width] = useWidth<HTMLDivElement>();
  useEffect(() => { if (width) act({ width: { pixels: width } }); }, [width]);

  useEffect(() => {
    const graph = tracks.current;
    const ruler = axis.current;
    if (!graph || !ruler) return;
    let drag: Drag | undefined;
    let controlDown = false;
    let pixels = 0;
    let last = 0;
    const key = (event: KeyboardEvent) => { controlDown = event.ctrlKey; };

    const wheel = (event: WheelEvent) => {
      if (drag || !event.deltaY || event.shiftKey || event.altKey || event.metaKey) return;
      const pixelWheel = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL;
      // Chromium sends a synthetic Ctrl modifier for pinch gestures.
      if (event.ctrlKey && (controlDown || !pixelWheel)) return;
      event.preventDefault();
      if (event.timeStamp - last > 180 || pixels * event.deltaY < 0) pixels = 0;
      last = event.timeStamp;
      pixels += event.deltaY;
      if (pixelWheel && Math.abs(pixels) < (event.ctrlKey ? 15 : 60)) return;
      pixels = 0;
      const box = ruler.getBoundingClientRect();
      if (!box.width) return;
      const at = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width));
      act({ wheel: { at, inward: event.deltaY < 0 } });
    };

    const down = (event: PointerEvent) => {
      if (drag || event.button !== 0 || !event.isPrimary || !(event.target instanceof Element)
        || !event.target.closest("#axis, .history-grid, .ram-history")) return;
      const box = ruler.getBoundingClientRect();
      if (!box.width) return;
      const start = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width));
      drag = { pointer: event.pointerId, x: event.clientX, start, width: box.width, offset: 0, sent: false, frame: 0 };
    };
    const send = () => {
      if (!drag) return;
      drag.frame = 0;
      act({ dragTimeline: { start: drag.sent ? null : drag.start, offset: drag.offset } });
      drag.sent = true;
    };
    const move = (event: PointerEvent) => {
      if (!drag || drag.pointer !== event.pointerId) return;
      const delta = event.clientX - drag.x;
      if (!graph.hasPointerCapture(event.pointerId)) {
        // Keep clicks on runs intact. Once dragging, the graph owns the release even if a run disappears.
        if (Math.abs(delta) < 4) return;
        graph.setPointerCapture(event.pointerId);
        graph.classList.add("panning");
      }
      drag.offset = delta / drag.width;
      if (!drag.frame) drag.frame = requestAnimationFrame(send);
    };
    const release = (event?: PointerEvent) => {
      if (!drag || (event && event.pointerId !== drag.pointer)) return;
      if (drag.frame) {
        cancelAnimationFrame(drag.frame);
        if (event?.type === "pointerup") send();
      }
      const { pointer } = drag;
      drag = undefined;
      graph.classList.remove("panning");
      if (graph.hasPointerCapture(pointer)) graph.releasePointerCapture(pointer);
    };
    const blur = () => { controlDown = false; release(); };
    const events = new AbortController();
    const { signal } = events;
    window.addEventListener("keydown", key, { signal });
    window.addEventListener("keyup", key, { signal });
    window.addEventListener("blur", blur, { signal });
    graph.addEventListener("wheel", wheel, { passive: false, signal });
    graph.addEventListener("pointerdown", down, { signal });
    window.addEventListener("pointermove", move, { signal });
    window.addEventListener("pointerup", release, { signal });
    window.addEventListener("pointercancel", release, { signal });
    graph.addEventListener("lostpointercapture", release, { signal });
    return () => { events.abort(); release(); };
  }, [axis]);

  return { tracks, axis, width };
}
