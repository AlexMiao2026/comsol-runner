import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Lane } from "../shared/contract";
import { act } from "../shared/jobAction";

const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);

// Pin plots that would be too short, then divide the remaining pixels in the original ratios.
function scale(start: number[], minimum: number[], total: number) {
  const result = [...minimum];
  let free = start.map((_, index) => index);
  while (free.length) {
    const weight = sum(free.map(i => start[i]!));
    const pinned = free.filter(i => total * start[i]! < minimum[i]! * weight);
    if (!pinned.length) {
      // Round boundaries so earlier rows cannot take a pixel from a minimum-height row.
      let cumulative = 0;
      let assigned = 0;
      for (const i of free) {
        cumulative += start[i]!;
        const end = Math.round(total * cumulative / weight);
        result[i] = end - assigned;
        assigned = end;
      }
      break;
    }
    total -= sum(pinned.map(i => minimum[i]!));
    free = free.filter(i => !pinned.includes(i));
  }
  return result;
}

function move(start: number[], minimum: number[], budget: number, index: number, delta: number, linked: boolean) {
  const total = sum(start);
  if (!linked) {
    const next = [...start];
    next[index] = Math.max(minimum[index]!, start[index]! + Math.min(delta, budget - total));
    return next;
  }
  if (index === start.length - 1) {
    return scale(start, minimum, Math.max(sum(minimum), Math.min(budget, total + delta)));
  }
  const room = start[index + 1]! - minimum[index + 1]!;
  const change = Math.max(minimum[index]! - start[index]!, Math.min(delta, room + budget - total));
  const next = [...start];
  next[index] = start[index]! + change;
  next[index + 1] = start[index + 1]! - Math.min(change, room);
  return next;
}

function usePlotSpace(showRam: boolean, hasBulk: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const [space, setSpace] = useState(0);
  useLayoutEffect(() => {
    const lanes = ref.current!;
    const page = lanes.closest<HTMLElement>("#queue")!;
    const list = page.querySelector<HTMLElement>("#list")!;
    // Measure the non-plot space, including wrapped controls and optional RAM strips.
    const measure = () => {
      const plots = Array.from(lanes.querySelectorAll<HTMLElement>(".plot"), plot => plot.offsetHeight);
      const bottom = Math.min(page.getBoundingClientRect().bottom, innerHeight - window.scrollY);
      const jobs = bottom - list.getBoundingClientRect().top - page.scrollTop;
      setSpace(Math.floor(sum(plots) + jobs - 170));
    };
    measure();
    const watcher = new ResizeObserver(measure);
    watcher.observe(page);
    page.querySelectorAll(".tools, #bulk").forEach(control => watcher.observe(control));
    window.addEventListener("resize", measure);
    return () => {
      watcher.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [showRam, hasBulk]);
  return { ref, space };
}

type Drag = { target: HTMLDivElement; pointer: number; y: number; index: number; start: number[]; delta: number; linked: boolean };

export function useLaneSizes(lanes: Lane[], showRam: boolean, hasBulk: boolean) {
  const { ref, space } = usePlotSpace(showRam, hasBulk);
  const defaults = lanes.map(lane => lane.defaultHeight);
  const minimum = lanes.map(lane => lane.minHeight);
  const budget = Math.max(space, sum(defaults) + 80);
  const layout = JSON.stringify(lanes.map(({ id, rows }) => [id, rows]));
  const [previous, setPrevious] = useState(layout);
  const [drag, setDrag] = useState<Drag>();
  // Keep the preview until the window returns the saved heights, even across engine updates.
  const [pending, setPending] = useState<number[]>();
  // Reset only the gesture when occupancy changes. Keep the plots and focused buttons mounted.
  if (previous !== layout) {
    setPrevious(layout);
    setDrag(undefined);
    setPending(undefined);
  }
  useEffect(() => {
    if (pending && lanes.every((lane, i) => lane.plotHeight === pending[i])) setPending(undefined);
  }, [lanes, pending]);
  const wanted = previous !== layout ? lanes.map(lane => lane.plotHeight) : drag ? move(drag.start, minimum, budget, drag.index, drag.delta, drag.linked)
    : pending ?? lanes.map(lane => lane.plotHeight);
  const heights = sum(wanted) > budget ? scale(wanted, minimum, budget) : wanted;
  const total = sum(heights);

  const target = drag?.target;
  const pointer = drag?.pointer;
  useLayoutEffect(() => {
    if (!target || pointer === undefined) return;
    const cancel = () => setDrag(undefined);
    const key = (event: KeyboardEvent) => { if (event.key === "Escape") cancel(); };
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", key);
      if (target.hasPointerCapture(pointer)) target.releasePointerCapture(pointer);
    };
  }, [target, pointer]);

  function save(next: number[], reset = false) {
    setPending(next);
    const heights = reset ? [] : lanes.map(({ id }, i) => ({ machine: id, pixels: next[i]! }));
    act({ resizeLanes: { heights } });
  }

  function divider(index: number) {
    const value = heights[index]!;
    const max = value + budget - total;
    return <div className={drag?.index === index ? "lane-divider resizing" : "lane-divider"}
      role="separator" tabIndex={0} aria-orientation="horizontal" title="Drag to resize this computer. Hold Shift to resize together. Double-click to reset."
      aria-label={lanes[index]!.name + " height"}
      aria-valuenow={value} aria-valuetext={value + " pixels"} aria-valuemax={max}
      aria-valuemin={minimum[index]}
      onPointerDown={event => {
        if (drag || event.button !== 0 || !event.isPrimary) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        setDrag({ target: event.currentTarget, pointer: event.pointerId, y: event.clientY, index, start: heights, delta: 0, linked: event.shiftKey });
      }}
      onPointerMove={event => {
        if (drag && event.pointerId === pointer) setDrag({ ...drag, delta: Math.round(event.clientY - drag.y) });
      }}
      onPointerUp={event => {
        if (!drag || event.pointerId !== pointer) return;
        const next = move(drag.start, minimum, budget, index, Math.round(event.clientY - drag.y), drag.linked);
        setDrag(undefined);
        if (next.some((height, i) => height !== drag.start[i])) save(next);
      }}
      onPointerCancel={event => { if (event.pointerId === pointer) setDrag(undefined); }}
      onLostPointerCapture={event => { if (event.pointerId === pointer) setDrag(undefined); }}
      onDoubleClick={() => save(defaults, true)}
      onKeyDown={event => {
        const step = event.key === "Home" ? minimum[index]! - value : event.key === "End" ? max - value
          : event.key === "ArrowDown" ? 8 : event.key === "ArrowUp" ? -8 : 0;
        if (!step || drag) return;
        event.preventDefault();
        save(move(heights, minimum, budget, index, step, event.shiftKey));
      }}
    />;
  }
  return { ref, heights, divider };
}
