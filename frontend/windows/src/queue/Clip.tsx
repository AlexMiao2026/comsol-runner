import type { CSSProperties } from "react";
import type { Clip } from "../shared/contract";
import { act } from "./act";

/** Keep even a point event visible at either end of the axis. */
export function ClipButton({ clip, axis }: { clip: Clip; axis: number }) {
  const width = Math.max(2, clip.width * axis - 1);
  const left = Math.min(clip.left * axis, axis - width);
  const room = width - 12; // border and padding
  const name = room > 0 && clip.names.find((text) => text && titlePen.measureText(text).width <= room);
  const more = name && clip.more.find((text) => detailPen.measureText(text).width <= room);
  const classes = ["clip", "hue-" + clip.hue, clip.look, clip.warned && "warned", clip.picked && "picked"];
  return (
    <button
      type="button"
      className={classes.filter(Boolean).join(" ")}
      style={{ left, width, "--top": clip.top, "--high": clip.rows } as CSSProperties}
      title={clip.about}
      aria-label={clip.about}
      aria-pressed={clip.picked}
      data-entry={clip.entry}
      data-run={clip.job}
      onClick={() => act({ open: { id: clip.job } })}
    >
      {name && <b>{name}</b>}
      {more && <small>{more}</small>}
    </button>
  );
}

const family = getComputedStyle(document.documentElement).fontFamily;
function penFor(font: string) {
  const pen = document.createElement("canvas").getContext("2d")!;
  pen.font = `${font} ${family}`;
  return pen;
}
const titlePen = penFor("700 12px");
const detailPen = penFor("12px");
