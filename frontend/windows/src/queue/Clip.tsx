import { type CSSProperties, useMemo } from "react";
import type { Clip } from "../shared/contract";
import { act } from "../shared/jobAction";
import { Priority } from "../shared/Priority";
import { useJobMenu } from "./useJobMenu";

type Kind = "actual" | "progress" | "next";
type Box = { x: number; y: number; w: number; h: number };
type Label = { x: number; y: number; w: number; line: number; length: number };

function fit(id: string, w: number, h: number) {
  const unit = id.length * 7.5;
  const full = w >= unit + 74 && h >= 13;
  const rotate = !full && h > w * 1.14;
  const length = rotate ? h : w;
  const depth = rotate ? w : h;
  const available = length > unit + 6 ? length - 6 : length * 0.92;
  const size = Math.min(12, depth * 0.87, available * 14 / unit);
  return { rotate, full, tiny: size < 7, w: Math.min(available, unit * size / 12), h: size * 1.12 };
}

// Sort occupied intervals across the label's height and choose the closest free gap.
function nearby(box: Box, used: Box[], width: number, height: number, id: string): Label | undefined {
  const cy = box.y + box.h / 2;
  const y = Math.max(0, Math.min(height - 13, cy - 6.5));
  const cx = box.x + box.w / 2;
  const w = 7 * id.length + 5;
  let start = 0;
  let x: number | undefined;
  function gap(end: number) {
    if (end - start < w) return;
    const left = Math.min(end - w, Math.max(start, cx - w / 2));
    if (x === undefined || Math.abs(left + w / 2 - cx) < Math.abs(x + w / 2 - cx)) x = left;
  }
  for (const other of used) {
    if (other.y + other.h < y - 1 || other.y > y + 14) continue;
    gap(other.x - 2);
    start = Math.max(start, other.x + other.w + 2);
  }
  gap(width);
  if (x === undefined) return;
  const end = x < cx ? x + w : x;
  return { x, y, w, line: Math.min(cx, end), length: Math.abs(cx - end) };
}

export function HistoryClips({ clips, width, core, height }: {
  clips: Clip[]; width: number; core: number; height: number;
}) {
  const layout = useMemo(() => {
    const boxes = clips.map(clip => ({
      x: Math.min(width - 2, clip.left * width), w: Math.max(2, clip.width * width),
      y: clip.top * core + 0.5, h: clip.rows * core - 1,
    }));
    const used = [...boxes].sort((a, b) => a.x - b.x);
    return clips.map((clip, index) => {
      const box = boxes[index]!;
      const id = clip.names.at(-1)!;
      const mark = fit(id, box.w, box.h);
      const label = mark.tiny && width ? nearby(box, used, width, height, id) : undefined;
      if (label) {
        const at = used.findIndex(other => other.x > label.x);
        used.splice(at < 0 ? used.length : at, 0, { ...label, h: 13 });
      }
      return { clip, mark, label };
    });
  }, [clips, width, core, height]);
  return layout.map(item => <ClipButton key={item.clip.key} {...item} kind="actual" />);
}

export function ClipButton({ clip, kind, mark, label }: {
  clip: Clip; kind: Kind; mark?: ReturnType<typeof fit>; label?: Label;
}) {
  const { triggers, menu } = useJobMenu(clip.job, clip.menu);
  const id = clip.names.at(-1)!;
  const name = clip.names[1];
  const classes = ["clip", kind, "hue-" + clip.hue, clip.look, clip.warned && "warned", clip.picked && "picked"];
  const style = { "--top": clip.top, "--high": clip.rows } as CSSProperties;
  if (kind === "actual") {
    // Even an instantaneous event at either edge has a clickable width.
    style.left = `min(${clip.left * 100}%, 100% - 2px)`;
    style.width = `max(2px, ${clip.width * 100}%)`;
    if (!mark?.full) classes.push("id-only");
  }
  const actions = {
    title: clip.about, "aria-label": clip.about, "aria-pressed": clip.picked,
    "data-entry": clip.entry, "data-run": clip.job,
    onClick: () => act({ open: { id: clip.job } }), ...triggers,
  };
  const unit = id.length * 7.5;
  return <>
    <button type="button" className={classes.filter(Boolean).join(" ")} style={style} {...actions}>
      {kind === "progress" ? <b>{clip.percent}%</b> : <>
        <svg className="clip-id" width={mark?.w ?? unit} height={mark?.h ?? 13}
          style={{ transform: mark?.rotate ? "rotate(-90deg)" : undefined }}
          viewBox={`0 0 ${unit} 14`} preserveAspectRatio="none" aria-hidden="true">
          <text x="50%" y="11" textAnchor="middle" fontSize="12" fontWeight="700"
            textLength={unit - 1} lengthAdjust="spacingAndGlyphs">{id}</text>
        </svg>
        {(!mark || mark.full) && <span>{name}</span>}
        {kind === "next" && <Priority hue={clip.priorityHue} />}
      </>}
    </button>
    {label && <div className={`callout hue-${clip.hue}`}>
      <i style={{ left: label.line, width: label.length, top: label.y + 6 }} />
      <button type="button" {...actions} tabIndex={-1}
        style={{ left: label.x, top: label.y, width: label.w }}>{id}</button>
    </div>}
    {menu}
  </>;
}
