const SHAPES = {
  queue: "M2 2h4.5v5H2zM9.5 2H14v3H9.5zM2 10h4.5v4H2zM9.5 8H14v6H9.5z",
  projects: "M1.5 5V3h5l1.5 2h6.5v9h-13zM5 9.5h6M8 7v5",
  jobs: "M5.5 3.3H14M5.5 8H14M5.5 12.7H14M1.7 3.3h.5M1.7 8h.5M1.7 12.7h.5",
  files: "M1.5 5V4q0-1.4 1.4-1.4h3l1.7 1.8H13q1.5 0 1.5 1.5v6q0 1.5-1.5 1.5H3q-1.5 0-1.5-1.5ZM1.5 6.8h13",
  settings: "M6.7 1l-.5 1.5-1.5.9L3 3 1.6 5.5l1.1 1.2v2.4l-1.1 1.4L3 13l1.7-.4 1.5.9.5 1.5h2.6l.5-1.5 1.5-.9 1.7.4 1.4-2.5-1.1-1.4V6.7l1.1-1.2L13 3l-1.7.4-1.5-.9L9.3 1zM10.3 8a2.3 2.3 0 1 1-4.6 0 2.3 2.3 0 1 1 4.6 0",
  fold: "M1 2h14v12H1zM6 2v12",
  memory: "M1 9h3l2-6 4 10 1.5-5H15",
  windows: "M1.5 2.5h13v8.5h-13zM8 11v2.5M5 13.5h6",
  mac: "M3 3h10v7.5H3zM1 13h14",
  linux: "M4.5 1.5h7v13h-7zM6.5 4h3M6.5 6.5h3M8 11.5v.6",
  folder: "M1.5 3.5h4.7l1.6 2h6.7v8h-13z",
  computers: "M1 2.5h9v7H1zM5.5 10v2M3.5 12h4M11 6h4v8h-5v-3",
  search: "M12 7A5 5 0 1 1 2 7a5 5 0 1 1 10 0M11 11l3.5 3.5",
  compress: "M1.5 4l3 4-3 4M14.5 4l-3 4 3 4M9.5 2l-3 12",
  waiting: "M14.5 8a6.5 6.5 0 1 1-13 0 6.5 6.5 0 1 1 13 0M8 4v4l3 1.5",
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
