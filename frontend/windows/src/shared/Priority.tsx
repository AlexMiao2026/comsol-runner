import "./priority.css";

export function Priority({ hue }: { hue: number }) {
  return (
    <svg className={"priority-mark priority-" + hue} viewBox="0 0 12 12" aria-hidden="true">
      {hue === 3 ? <path d="M7 0 1 7h4l-1 5 7-8H7Z" /> : <>
        <rect x="0" y="8" width="3" height="4" />
        <rect x="4" y="5" width="3" height="7" className={hue === 5 ? "idle" : ""} />
        <rect x="8" y="1" width="3" height="11" className={hue === 2 ? "" : "idle"} />
      </>}
    </svg>
  );
}
