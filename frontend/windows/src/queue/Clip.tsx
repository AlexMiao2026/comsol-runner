import type { CSSProperties } from "react";
import type { Clip } from "../shared/contract";
import { act } from "../shared/jobAction";
import { Priority } from "../shared/Priority";
import { useJobMenu } from "./useJobMenu";

type Kind = "actual" | "progress" | "next";

export function ClipButton({ clip, kind }: { clip: Clip; kind: Kind }) {
  const { triggers, menu } = useJobMenu(clip.job, clip.menu);
  const classes = ["clip", kind, "hue-" + clip.hue, clip.look, clip.warned && "warned", clip.picked && "picked"];
  const style = { "--top": clip.top, "--high": clip.rows } as CSSProperties;
  if (kind === "actual") {
    // Even an instantaneous event at either edge has a clickable width.
    style.left = `min(${clip.left * 100}%, 100% - 2px)`;
    style.width = `max(2px, ${clip.width * 100}%)`;
  }
  return <>
    <button
      type="button"
      className={classes.filter(Boolean).join(" ")}
      style={style}
      title={clip.about}
      aria-label={clip.about}
      aria-pressed={clip.picked}
      data-entry={clip.entry}
      data-run={clip.job}
      onClick={() => act({ open: { id: clip.job } })}
      {...triggers}
    >
      {kind === "progress" ? `${clip.percent}%` : (
        <>
          {kind === "next" && <Priority hue={clip.priorityHue} />}
          <b>{clip.names[0]}</b>
          <strong>{clip.names.at(-1)}</strong>
          <em>{clip.names[1]}</em>
          <small>{clip.more[0]}</small>
        </>
      )}
    </button>
    {menu}
  </>;
}
