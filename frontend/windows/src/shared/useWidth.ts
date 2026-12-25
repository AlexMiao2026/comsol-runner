import { type RefObject, useLayoutEffect, useRef, useState } from "react";

/** The width of an element in pixels, also after it has changed. 0 until it is drawn. */
export function useWidth<T extends Element>(): [RefObject<T | null>, number] {
  const node = useRef<T>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    if (!node.current) return;
    // The borderless axis needs a real width for clip labels on the first paint.
    setWidth(node.current.getBoundingClientRect().width);
    const watcher = new ResizeObserver(([entry]) => entry && setWidth(entry.contentRect.width));
    watcher.observe(node.current);
    return () => watcher.disconnect();
  }, []);
  return [node, width];
}
