const SHAPES = {
  windows: "M1.5 2.5h13v8.5h-13zM8 11v2.5M5 13.5h6",
  mac: "M3 3h10v7.5H3zM1 13h14",
  linux: "M4.5 1.5h7v13h-7zM6.5 4h3M6.5 6.5h3M8 11.5v.6",
  folder: "M1.5 3.5h4.7l1.6 2h6.7v8h-13z",
  running: "M5 3.5v9l7-4.5z",
  done: "M3 8.5l3.2 3.2L13 4.8",
  failed: "M4 4l8 8M12 4l-8 8",
  stopped: "M4.5 4.5h7v7h-7z",
  paused: "M5.5 3.5v9M10.5 3.5v9",
  chevron: "M6 3.5L10.5 8 6 12.5",
  add: "M8 2.5v11M2.5 8h11",
  again: "M3 7a5 5 0 1 1 .5 4M2.5 3.5V7H6",
  remove: "M4 4l8 8M12 4l-8 8",
};

export type Shape = keyof typeof SHAPES;

export function Icon({ shape, className = "" }: { shape: Shape; className?: string }) {
  return (
    <svg className={`icon ${className}`} viewBox="0 0 16 16" aria-hidden="true">
      <path d={SHAPES[shape]} />
    </svg>
  );
}
