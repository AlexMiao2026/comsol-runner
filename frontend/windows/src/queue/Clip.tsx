import { invoke } from "@tauri-apps/api/core";
import { memo, type CSSProperties, useEffect, useMemo, useState } from "react";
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
  const size = Math.min(13, depth * 0.87, available * 12 / unit);
  return { rotate, full, tiny: size < 12, w: Math.min(available, unit * size / 12), h: size * 1.12 };
}

export const HistoryClips = memo(function HistoryClips({ clips, width, core, height }: {
  clips: Clip[]; width: number; core: number; height: number;
}) {
  const [plan, setPlan] = useState<{ key: string; labels: Array<Box | null> }>();
  const { boxes, marks, widths, key } = useMemo(() => {
    const boxes = clips.map(clip => ({
      x: Math.min(width - 2, clip.left * width), w: Math.max(2, clip.width * width),
      y: clip.top * core + 0.5, h: clip.rows * core - 3,
    }));
    const marks = boxes.map((box, i) => fit(clips[i]!.names.at(-1)!, box.w, box.h));
    const widths = marks.map((mark, i) => mark.tiny ? 8 * clips[i]!.names.at(-1)!.length + 5 : 0);
    const key = width && widths.some(Boolean) ? JSON.stringify([width, height, boxes, widths]) : "";
    return { boxes, marks, widths, key };
  }, [clips, width, core, height]);
  useEffect(() => {
    if (!key || key === plan?.key) return;
    let current = true;
    void invoke<Array<Box | null>>("place_labels", { boxes, widths, width, height }).then(labels => {
      if (current) setPlan({ key, labels });
    });
    return () => { current = false; };
  }, [boxes, height, width, widths, key, plan]);
  return clips.map((clip, i) => {
    const box = boxes[i]!;
    const tag = plan?.key === key ? plan.labels[i] : null;
    const cx = box.x + box.w / 2;
    const end = tag ? (tag.x < cx ? tag.x + tag.w : tag.x) : cx;
    const label = tag ? { ...tag, line: Math.min(cx, end), length: Math.abs(cx - end) } : undefined;
    return <ClipButton key={clip.key} clip={clip} mark={marks[i]!} label={label} kind="actual" />;
  });
});

export const ClipButton = memo(function ClipButton({ clip, kind, mark, label }: {
  clip: Clip; kind: Kind; mark?: ReturnType<typeof fit>; label?: Label | undefined;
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
    {label && <div className={`callout hue-${clip.hue}`}>
      <i style={{ left: label.line, width: label.length, top: label.y + 6 }} />
      <button type="button" {...actions} tabIndex={-1}
        style={{ left: label.x, top: label.y, width: label.w }}>{id}</button>
    </div>}
    {menu}
  </>;
});
