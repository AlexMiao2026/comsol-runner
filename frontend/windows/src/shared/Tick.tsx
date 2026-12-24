import { type ComponentProps, useLayoutEffect, useRef } from "react";

/** The middle state of a checkbox is a DOM property, not an HTML attribute. */
export function Tick({ mixed = false, ...props }: ComponentProps<"input"> & { mixed?: boolean }) {
  const box = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (box.current) box.current.indeterminate = mixed;
  });
  return <input type="checkbox" {...props} ref={box} />;
}
