import type { CSSProperties } from "react";
import type { Param, Progress, QueueView, Row } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { Tick } from "../shared/Tick";
import { act } from "./act";
import { Commands, Field } from "./Controls";
import { JobDetail } from "./Detail";
import { dragRow } from "./drag";

/** The two tables share columns so the target and actual computers line up. */
export function List({ view }: { view: QueueView }) {
  return (
    <div id="job-lists">
      <div className="table" id="list" role="table" aria-label="Waiting jobs">
        <Header title={view.waitingTitle} tickAll={view.tickAll} />
        {view.rows.map((row) => <JobRow key={row.id} row={row} />)}
        {view.nothing && <p className="none">{view.nothing}</p>}
      </div>
      <div className="table" id="finished" role="table" aria-label="Ended jobs">
        <Header title={view.finishedTitle} />
        {view.finished.map((row) => <JobRow key={row.id} row={row} />)}
        {!view.finished.length && <p className="none">No ended jobs.</p>}
        {view.timeline.more && <button type="button" className="small" id="older-runs" onClick={() => act("olderRuns")}>{view.timeline.more}</button>}
      </div>
    </div>
  );
}

function Header({ title, tickAll }: { title: string; tickAll?: QueueView["tickAll"] }) {
  const waiting = tickAll !== undefined;
  return (
    <div className="cells head" role="row">
      <div className="c-tick" role="columnheader">
        {waiting && <Tick aria-label="Tick all shown waiting jobs" disabled={!tickAll} checked={tickAll?.checked ?? false}
          mixed={tickAll?.mixed} onChange={(event) => act({ tickAll: { ticked: event.currentTarget.checked } })} />}
      </div>
      <div role="columnheader" />
      <div className="c-name" role="columnheader">{title}</div>
      <div className="params" role="columnheader">Parameters</div>
      <div className="c-machine" role="columnheader">{waiting ? "Target computer" : "Ran on"}</div>
      <div className="c-cores" role="columnheader">Cores, memory</div>
      <div className="c-priority" role="columnheader">Priority</div>
      <div className="progress" role="columnheader">{waiting ? "Status" : "Result"}</div>
      <div role="columnheader" />
    </div>
  );
}

export function JobRow({ row }: { row: Row }) {
  const { id, look, detail, controls, movable } = row;
  const open = () => act({ open: { id } });
  const inline = (kind: "machine" | "cores" | "priority", text: string) => {
    const field = controls.fields.find((field) => field.kind === kind);
    return field ? <Field target={controls.target} field={field} /> : <span>{text}</span>;
  };
  const classes = ["row", `hue-${row.hue}`, look, detail && "opened", row.ticked && "ticked"];
  const sign = row.place && look === "waiting" ? row.place : look !== "waiting" && <Icon shape={look} />;
  return (
    <div className={classes.filter(Boolean).join(" ")} role="row" data-entry={id} data-movable={movable}>
      <div className="cells" onClick={(event) => { if (!(event.target as Element).closest("button, select, input")) open(); }}>
        <div className="c-tick" role="cell">
          {row.ticked !== null && <Tick aria-label={`Tick ${id}`} checked={row.ticked}
            onChange={(event) => act({ tick: { id, ticked: event.currentTarget.checked } })} />}
        </div>
        <div role="cell">
          {movable ? (
            <button type="button" className={`sign ${look}`} onClick={open}
              title="Drag or use the up and down arrows to change the order"
              aria-label={`${id}, place ${row.place} in the queue. Use the up and down arrows to move.`}
              onPointerDown={(event) => dragRow(event, id)}
              onKeyDown={(event) => {
                if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
                event.preventDefault();
                act({ step: { id, down: event.key === "ArrowDown" } });
              }}
            >{sign}</button>
          ) : <span className={`sign ${look}`} role="img" aria-label={look}>{sign}</span>}
        </div>
        <div className="c-name" role="cell">
          <button type="button" className="name" aria-expanded={Boolean(detail)} onClick={open}>
            <Icon shape="chevron" className="chevron" />
            <b>{row.name}</b>
            <small>{row.about}</small>
          </button>
        </div>
        <div className="params" role="cell">
          {row.file && <code>{row.file}</code>}
          {row.params.map((param) => <ParamChip key={param.name + param.value} param={param} />)}
        </div>
        <div className="c-machine" role="cell">{inline("machine", row.machine)}{row.gpu && <small>GPU</small>}</div>
        <div className="c-cores" role="cell">{inline("cores", row.cores)}<small>{row.memory}</small></div>
        <div className={`c-priority hue-${row.priorityHue}`} role="cell">{inline("priority", row.priority)}</div>
        <div className="progress" role="cell">
          <ProgressCell progress={row.progress} />
          {row.resume && (
            <button type="button" className="small" title={row.resume} aria-label={"Resume " + id}
              onClick={() => act({ command: { target: controls.target, command: "resume" } })}>Resume</button>
          )}
        </div>
        <div className="c-act" role="cell"><Commands controls={controls} compact /></div>
      </div>
      {detail && <JobDetail job={id} archive={row.archive} detail={detail} />}
    </div>
  );
}

function ParamChip({ param: { name, value, varies } }: { param: Param }) {
  return <span className={varies ? "param varies" : "param"}>{name && <i>{name} </i>}{value}</span>;
}

function ProgressCell({ progress: { parts, percent, text, more, remark } }: { progress: Progress }) {
  const batch = parts.length > 1;
  return (
    <div>
      {batch && (
        <div className="strip">
          {parts.map((part, i) => <i key={i} className={part.look} style={{ flexGrow: part.runs, "--share": `${part.percent}%` } as CSSProperties} />)}
        </div>
      )}
      {!batch && percent && <div className="bar"><i style={{ width: percent }} /></div>}
      <p>{percent && <b>{percent} </b>}{text}{more && <small>, {more}</small>}</p>
      {remark && <p className={remark.tone}>{remark.text}</p>}
    </div>
  );
}
