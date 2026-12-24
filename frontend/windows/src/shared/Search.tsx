import { useEffect, useRef } from "react";

/** A search field. While somebody types in it, it keeps what they type. */
export function Search({ text, hint, label, find }: { text: string; hint: string; label: string; find: (text: string) => void }) {
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (field.current && document.activeElement !== field.current) field.current.value = text;
  }, [text]);
  return <input ref={field} type="search" defaultValue={text} placeholder={hint} aria-label={label} onChange={(e) => find(e.target.value)} />;
}
