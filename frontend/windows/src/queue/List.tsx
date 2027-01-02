import { memo, type CSSProperties, useLayoutEffect, useRef, useState } from "react";
import type { QueueFieldKind, QueueView, Row } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { Windowed } from "../shared/Windowed";
import { Tick } from "../shared/Tick";
import { act } from "../shared/jobAction";
import { Commands, Field, PriorityMenu, type PriorityPopup } from "../shared/JobControls";
import { Priority } from "../shared/Priority";
import { dragRow } from "./drag";
import { inspect, useJobMenu } from "./useJobMenu";

/** Keep active, queued and finished rows on one grid, including while a drag scrolls it. */
export function List({ view }: { view: QueueView }) {
  return (
    <div id="list" className="table" role="table" aria-label="Job queue"
      aria-rowcount={1 + view.active.length + view.rows.length + (view.collapsed ? 0 : view.finished.length)}>
      <Header tickAll={view.tickAll} />
      <div id="active" role="rowgroup">{view.active.map((row, i) => <JobRow key={row.id} row={row} index={i + 2} />)}</div>
      <div id="rows" role="rowgroup"><Rows entries={view.rows} start={view.active.length + 2} /></div>
      {!view.active.length && view.nothing && <p className="none">{view.nothing}</p>}
      <div className="finished-heading">
        <button type="button" className="small plain" aria-expanded={!view.collapsed} aria-controls="ended"
          onClick={() => act("toggleFinished")}><Icon shape="chevron" />{view.finishedTitle}</button>
      </div>
      <div id="ended" role="rowgroup" hidden={view.collapsed}>
        {!view.collapsed && <Rows entries={view.finished} start={view.active.length + view.rows.length + 2} />}
        {!view.finished.length && <p className="none">No finished jobs.</p>}
        {view.timeline.more && <button type="button" className="small" id="older-runs" onClick={() => act("olderRuns")}>{view.timeline.more}</button>}
      </div>
    </div>
  );
}

const rowKey = (row: Row) => row.id;
const narrow = matchMedia("(max-width: 755px)");
const rowHeight = () => narrow.matches ? 47 : 36;

const Rows = memo(function Rows({ entries, start }: { entries: Row[]; start: number }) {
  const selected = entries.find(row => row.preview.length)?.id;
  return <Windowed rowGroup items={entries} itemKey={rowKey} estimate={rowHeight} selected={selected}>
    {(row, i) => <JobRow row={row} index={start + i} />}
  </Windowed>;
});

function Header({ tickAll }: Pick<QueueView, "tickAll">) {
  return (
    <div className="cells head" role="row" aria-rowindex={1}>
      <div role="columnheader" />
      <div className="c-tick" role="columnheader">
        {<Tick aria-label="Tick all shown queued jobs" disabled={!tickAll} checked={tickAll?.checked ?? false}
          mixed={tickAll?.mixed} onChange={(event) => act({ tickAll: { ticked: event.currentTarget.checked } })} />}
      </div>
      <div className="c-id" role="columnheader">ID</div>
      <div className="c-name" role="columnheader">Job</div>
      <div className="c-project" role="columnheader">Project</div>
      <div className="c-runtime" role="columnheader">Runtime</div>
      <div className="c-machine" role="columnheader">Platform</div>
      <div className="c-cores" role="columnheader">CPU</div>
      <div className="c-memory" role="columnheader">RAM</div>
      <div className="c-gpu" role="columnheader">GPU</div>
      <div className="c-priority" role="columnheader">Priority</div>
      <div className="progress" role="columnheader">Status</div>
      <div className="c-time" role="columnheader">Start time</div>
      <div className="c-time" role="columnheader">End time</div>
      <div className="c-time elapsed" role="columnheader">Elapsed</div>
      <div className="c-act" role="columnheader" />
    </div>
  );
}

const JobRow = memo(function JobRow({ row, index }: { row: Row; index: number }) {
  const { id, look, preview, controls, movable } = row;
  const [gripMenu, setGripMenu] = useState<PriorityPopup>();
  const priority = controls.fields.find((field) => field.kind === "priority");
  const element = useRef<HTMLDivElement>(null);
  const opened = preview.length > 0;
  const selected = opened ? row.detail?.controls.target ?? id : undefined;
  const { triggers, menu } = useJobMenu(selected ?? id, controls);
  useLayoutEffect(() => {
    if (selected) element.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [selected]);
  const open = () => act({ open: { id: selected ?? id } });
  const inline = (kind: QueueFieldKind, text: string) => {
    const field = controls.fields.find((field) => field.kind === kind);
    return field ? <Field target={controls.target} expected={controls.expected} field={field} /> : <span title={text}>{text}</span>;
  };
  const classes = ["row", `hue-${row.hue}`, look, opened && "opened", row.ticked && "ticked", row.boundary && "boundary"];
  return (
    <div ref={element} className={classes.filter(Boolean).join(" ")} role="row" aria-rowindex={index} data-entry={id} data-movable={movable} {...triggers}>
      <div className="cells" onClick={(event) => { if (!(event.target as Element).closest("button, select, input")) open(); }}>
        <div role="cell">
          {movable ? (
            <button type="button" className="grip" onClick={(event) => {
              const box = event.currentTarget.getBoundingClientRect();
              if (priority) setGripMenu({ at: { x: box.left, y: box.bottom }, target: controls.target ?? id,
                field: priority, expected: controls.expected });
            }}
              title="Drag or use the arrow keys to move. Click to set priority."
              aria-haspopup="menu" aria-expanded={Boolean(gripMenu)}
              aria-label={`Move ${id}, place ${row.place}, or set priority`}
              onPointerDown={(event) => dragRow(event, id)}
              onKeyDown={(event) => {
                if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
                event.preventDefault();
                act({ step: { id, down: event.key === "ArrowDown" } });
              }}
            />
          ) : null}
        </div>
        <div className="c-tick" role="cell">
          {row.ticked !== null && <Tick aria-label={`Tick ${id}`} checked={row.ticked}
            onChange={(event) => act({ tick: { id, ticked: event.currentTarget.checked } })} />}
        </div>
        <div className="c-id" role="cell"><code title={row.about}>{row.displayId}</code></div>
        <div className="c-name" role="cell">
          <button type="button" className="name" title={row.about} aria-label={"Preview " + row.name} aria-expanded={opened} onClick={open}>
            <b>{row.name}</b>
          </button>
        </div>
        <div className="c-project" role="cell" title={row.project}>{row.project}</div>
        <div className="c-runtime" role="cell">{row.runtime}</div>
        <div className="c-machine" role="cell"><Icon shape={row.system ?? "computers"} />{inline("machine", row.machine)}</div>
        <div className="c-cores" role="cell">{inline("cores", row.cores)}</div>
        <div className="c-memory" role="cell">{inline("memory", row.memory)}</div>
        <div className="c-gpu" role="cell">{inline("gpu", row.gpuText)}</div>
        <div className="c-priority" role="cell">
          {priority ? <Field target={controls.target} expected={controls.expected} field={priority} /> :
            <span className={"priority-label priority-" + row.priorityHue}><Priority hue={row.priorityHue} />{row.priority}</span>}
        </div>
        <div className="progress" role="cell" title={[row.progress.text, row.progress.more, row.progress.remark?.text, row.nextHint].filter(Boolean).join("\n")}>
          <ProgressCell row={row} />
          {row.resume && (
            <button type="button" className="small" title={row.resume} aria-label={"Resume " + id}
              onClick={() => act({ command: { target: controls.target, command: "resume" } })}>Resume</button>
          )}
        </div>
        <div className="c-time started" role="cell" title={row.timeHint}>{row.started}</div>
        <div className="c-time ended" role="cell" title={row.timeHint}>{row.ended}</div>
        <div className="c-time elapsed" role="cell" title={row.timeHint}>{row.elapsed}</div>
        <div className="c-act" role="cell">
          <Commands controls={controls} compact />
          <button type="button" className="inspect" title="Open in Jobs" aria-label={"Open " + row.name + " in Jobs"}
            onClick={() => inspect(selected ?? id)}>↗</button>
        </div>
      </div>
      {opened && <div className="job-preview" role="cell">
        {preview.map(({ name, value }) => (
          <span key={name} title={`${name} · ${value}`}><small>{name}</small>{value}</span>
        ))}
      </div>}
      {menu}
      {gripMenu && <PriorityMenu {...gripMenu} close={() => setGripMenu(undefined)} />}
    </div>
  );
});

function ProgressCell({ row }: { row: Row }) {
  const { parts, percent, text, remark } = row.progress;
  const batch = parts.length > 1;
  return (
    <div className={row.lastSeen ? "cached" : row.look}>
      <p className="status">
        <Icon shape={row.lastSeen ? "waiting" : row.look} />
        <span>{batch ? text : row.status}</span>
        {percent && <b>{percent}</b>}
        {row.place !== null && <small>#{row.place}</small>}
      </p>
      {batch && (
        <div className="strip">
          {parts.map((part, i) => <i key={i} className={part.look} style={{ flexGrow: part.runs, "--share": `${part.percent}%` } as CSSProperties} />)}
        </div>
      )}
      {!batch && percent && <div className="bar" role="progressbar" aria-label={`${row.displayId} progress`}
        aria-valuenow={parts[0]?.percent}><i style={{ width: percent }} /></div>}
      {remark && <p className={`remark ${remark.tone}`}>{remark.text}</p>}
    </div>
  );
}
