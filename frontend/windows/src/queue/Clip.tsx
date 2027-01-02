import { memo, type CSSProperties } from "react";
import type { Clip } from "../shared/contract";
import { act } from "../shared/jobAction";
import { Priority } from "../shared/Priority";
import { CompactRuns, type RunRect } from "./CompactRuns";
import { useJobMenu } from "./useJobMenu";

type Kind = "actual" | "progress" | "next";
function fit(id: string, w: number, h: number) {
  const unit = id.length * 7.5;
  const full = w >= unit + 74 && h >= 15;
  const rotate = !full && w < unit + 4 && h > w;
  const length = (rotate ? h : w) - 4;
  const depth = (rotate ? w : h) - 2;
  const size = Math.min(13, Math.floor(depth / 1.12), Math.floor(length * 12 / unit));
  return { rotate, full, tiny: size < 11, w: unit * size / 12, h: size * 1.12 };
}

export const HistoryClips = memo(function HistoryClips({ clips, width, core }: {
  clips: Clip[]; width: number; core: number;
}) {
  const small: RunRect[] = [];
  const buttons = [];
  for (const clip of clips) {
    // Snap duration separately so a moving origin cannot toggle text at a fit threshold.
    const length = Math.max(2, Math.round(clip.width * width));
    const left = Math.max(0, Math.min(width - length, Math.round(clip.left * width)));
    const height = clip.rows * core - 3;
    const mark = fit(clip.names.at(-1)!, length, height);
    if (mark.tiny) small.push({ clip, left, top: clip.top * core + 0.5, width: length, height });
    else buttons.push(<ClipButton key={clip.key} clip={clip} left={left} length={length} kind="actual" mark={mark} />);
  }
  return <>
    {small.length > 0 && <CompactRuns boxes={small} width={width} />}
    {buttons}
  </>;
});

export const ClipButton = memo(function ClipButton({ clip, kind, mark, left, length }: {
  clip: Clip; kind: Kind; mark?: ReturnType<typeof fit>; left?: number; length?: number;
}) {
  const { triggers, menu } = useJobMenu(clip.job, clip.menu);
  const id = clip.names.at(-1)!;
  const name = clip.names[1];
  const classes = ["clip", kind, "hue-" + clip.hue, clip.look, clip.warned && "warned", clip.picked && "picked"];
  const style = { "--top": clip.top, "--high": clip.rows } as CSSProperties;
  if (kind === "actual") {
    style.left = left;
    style.width = length;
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
        {!mark?.tiny && <svg className="clip-id" width={mark?.w ?? unit} height={mark?.h ?? 15}
          style={{ transform: mark?.rotate ? "rotate(-90deg)" : undefined }}
          viewBox={`0 0 ${unit} 14`} preserveAspectRatio="none" aria-hidden="true">
          <text x="50%" y="11" textAnchor="middle" fontSize="13" fontWeight="700"
            textLength={unit - 1} lengthAdjust="spacingAndGlyphs">{id}</text>
        </svg>}
        {(!mark || mark.full) && <span>{name}</span>}
        {(!mark || mark.full) && <small className="clip-cores">{clip.cores}</small>}
        {kind === "next" && <Priority hue={clip.priorityHue} />}
      </>}
    </button>
    {menu}
  </>;
});
