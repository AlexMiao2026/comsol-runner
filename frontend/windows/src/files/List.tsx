import { memo } from "react";
import type { Cleaning, FileList, FileOrder } from "../shared/contract";
import { send } from "../shared/runner";
import { Tick } from "../shared/Tick";
import "./list.css";

const columns: Record<FileOrder, string> = {
  name: "Name", type: "Type", project: "Project", job: "Job", category: "Category",
  size: "Size", created: "Created", modified: "Modified",
};

export const List = memo(function List({ data, cleaning }: { data: FileList; cleaning: Cleaning }) {
  const tick = (folder: string, picked: boolean) => send({ files: { tick: { folder, picked } } });
  return <>
    <div className="table file-list" key={data.position} tabIndex={0} aria-label="File list">
      <div className="file-line-grid head">
        <Tick disabled={!cleaning.canTickAll} aria-label="Select all listed finished files"
          checked={cleaning.allTicked} mixed={cleaning.partlyTicked}
          onChange={event => send({ files: { tickAll: { picked: event.currentTarget.checked } } })} />
        {Object.entries(columns).map(([key, label]) =>
          <button key={key} className="plain" aria-pressed={data.order === key}
            onClick={() => send({ files: { by: { order: key as FileOrder } } })}>
            {label} {data.order !== key ? "↕" : data.descending ? "↓" : "↑"}
          </button>)}
      </div>
      {data.message && <p className="none" role="status">{data.message}</p>}
      {data.lines.map(f => <div className={"file-line-grid file-line hue-" + f.hue} key={f.key} data-picked={f.ticked}>
        <Tick aria-label={"Select " + f.key} checked={f.ticked} onChange={event => tick(f.key, event.currentTarget.checked)} />
        <button className="file-title plain" title={f.path} onClick={() => tick(f.key, !f.ticked)}>
          <svg className="icon" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 1h6l4 4v10H3ZM9 1v5h4M6 9h4M6 12h3" /></svg>
          <span>{f.name}</span>
        </button>
        <span title={f.fileType}>{f.fileType}</span>
        <span title={f.project}>{f.project}</span>
        <span title={f.job + "\n" + f.path}>{f.job}</span>
        <span className="file-kind" title={f.category}>{f.category}</span>
        <span>{f.size}</span><time>{f.created}</time><time>{f.modified}</time>
        <button className="plain" aria-label={"Show in folder · " + f.path} title={"Show in folder · " + f.path}
          onClick={() => send({ files: { reveal: { folder: f.key } } })}>↗</button>
      </div>)}
    </div>
    <div className="file-pager">
      <span>{data.position}</span>
      <button disabled={!data.previous} aria-label="Previous files" onClick={() => send({ files: { step: { forward: false } } })}>←</button>
      <button disabled={!data.next} aria-label="Next files" onClick={() => send({ files: { step: { forward: true } } })}>→</button>
    </div>
  </>;
});
