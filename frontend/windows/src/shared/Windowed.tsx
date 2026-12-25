import { Fragment, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";

type Props<T> = {
  items: T[];
  itemKey: (item: T) => string;
  estimate: (item: T) => number;
  selected?: string | undefined;
  /** A row group shares the table's scroll position with the other sections. */
  rowGroup?: boolean;
  children: (item: T, index: number) => ReactNode;
};

/** Keep the row with keyboard focus, its tab neighbours and an open preview mounted. */
export function Windowed<T>(props: Props<T>) {
  if (!props.rowGroup && props.items.length < 100) {
    return props.items.map((item, i) => <Fragment key={props.itemKey(item)}>{props.children(item, i)}</Fragment>);
  }
  return <Viewport {...props} />;
}

function Viewport<T>({ items, itemKey, estimate, selected, rowGroup, children }: Props<T>) {
  const list = useRef<HTMLDivElement>(null);
  // Measure before the first paint. A lower group may be entirely below the fold.
  const [range, setRange] = useState<readonly [number, number]>([0, 0]);
  const [focused, focus] = useState<string>();
  const [revision, update] = useState(0);
  const heights = useRef(new Map<string, number>());
  const { keys, offsets } = useMemo(() => {
    const keys = items.map(itemKey);
    const offsets = [0];
    items.forEach((item, i) => offsets.push(offsets[i]! + (heights.current.get(keys[i]!) ?? estimate(item))));
    return { keys, offsets };
  }, [items, itemKey, estimate, revision]);
  useLayoutEffect(() => {
    const root = list.current;
    const scroll = rowGroup ? root?.closest<HTMLElement>('[role="table"]') : root?.parentElement;
    if (!root || !scroll) return;
    const measured = heights.current;
    const live = new Set(keys);
    for (const key of measured.keys()) if (!live.has(key)) measured.delete(key);
    function index(y: number) {
      let lo = 0, hi = keys.length;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (offsets[mid + 1]! < y) lo = mid + 1;
        else hi = mid;
      }
      return lo;
    }
    function measure() {
      const page = getComputedStyle(scroll!).overflowY === "visible";
      const top = (page ? 0 : scroll!.getBoundingClientRect().top) - root!.getBoundingClientRect().top;
      const height = page ? window.innerHeight : scroll!.clientHeight;
      const buffer = rowGroup ? 240 : 700;
      const first = index(top - buffer);
      const last = Math.min(keys.length, index(top + height + buffer) + 1);
      setRange(old => old[0] === first && old[1] === last ? old : [first, last]);
    }
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroll);
    // An expanded row above this section moves its origin without resizing the table.
    if (rowGroup) {
      for (const sibling of scroll.children) {
        if (sibling === root.parentElement) break;
        observer.observe(sibling);
      }
    }
    window.addEventListener("scroll", measure, { passive: true });
    window.addEventListener("resize", measure);
    scroll.addEventListener("scroll", measure, { passive: true });
    return () => {
      scroll.removeEventListener("scroll", measure);
      window.removeEventListener("scroll", measure);
      window.removeEventListener("resize", measure);
      observer.disconnect();
    };
  }, [keys, offsets, rowGroup]);
  useLayoutEffect(() => {
    if (!list.current) return;
    const observer = new ResizeObserver(entries => {
      let changed = false;
      for (const entry of entries) {
        const index = Number((entry.target as HTMLElement).dataset.index);
        const height = entry.borderBoxSize[0]?.blockSize;
        if (height && height !== offsets[index + 1]! - offsets[index]!) {
          heights.current.set(keys[index]!, height);
          changed = true;
        }
      }
      if (changed) update(n => n + 1);
    });
    for (const row of list.current.querySelectorAll(":scope > [data-index]")) observer.observe(row);
    return () => observer.disconnect();
  }, [range, keys, offsets, selected, focused]);

  const shown = new Set<number>();
  // Tab and Shift+Tab can enter a scrolled group from either end.
  if (rowGroup && keys.length) {
    shown.add(0);
    shown.add(keys.length - 1);
  }
  for (let i = range[0]; i < Math.min(range[1], keys.length); i++) shown.add(i);
  for (const key of [selected, focused]) {
    const index = key ? keys.indexOf(key) : -1;
    if (index >= 0) for (let i = Math.max(0, index - 1); i <= Math.min(keys.length - 1, index + 1); i++) shown.add(i);
  }
  return <div ref={list} style={{ position: "relative", height: offsets.at(-1) }}
    onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget)) focus(undefined); }}>
    {Array.from(shown).sort((a, b) => a - b).map(i => (
      <div key={keys[i]} data-index={i} role={rowGroup ? "presentation" : "group"}
        aria-label={rowGroup ? undefined : keys[i]} onFocus={() => focus(keys[i])}
        style={{ position: "absolute", left: 0, right: 0, top: offsets[i] }}>
        {children(items[i]!, i)}
      </div>
    ))}
  </div>;
}
