import { useLayoutEffect, useRef, useState } from "react";
import type { JobChoice, JobFilter, JobsView, Row } from "../shared/contract";
import { PriorityMenu, Stop, type PriorityPopup } from "../shared/JobControls";
import { Priority } from "../shared/Priority";
import { Search } from "../shared/Search";
import { send } from "../shared/runner";
import { JobDetail } from "./Detail";
import { Windowed } from "../shared/Windowed";
import "./jobs.css";

const jobKey = (row: JobChoice) => row.id;
const jobHeight = (row: JobChoice) => 55 + (row.group ? 28 : 0);

const filters: Record<JobFilter, string> = {
  all: "All", running: "Running", queued: "Queued", finished: "Finished", failed: "Failed", stopped: "Stopped",
};

export function Jobs({ view }: { view: JobsView }) {
  return (
    <section className="page" id="jobs" aria-label="Jobs">
      <aside aria-label="Job list">
        <Search text={view.find} hint="Find jobs" label="Find jobs" find={text => send({ jobs: { find: { text } } })} />
        <div className="job-filters">
          <select value={view.filter} aria-label="Job status"
            onChange={event => send({ jobs: { filter: { filter: event.currentTarget.value as JobFilter } } })}>
            {Object.entries(filters).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
          </select>
          <button type="button" className="small plain" title="Reverse list order" aria-pressed={view.reversed}
            onClick={() => send({ jobs: "reverse" })}>⇅ Reverse</button>
        </div>
        <div className="job-choices">
          <Windowed items={view.rows} itemKey={jobKey} estimate={jobHeight} selected={view.selected?.id}>
            {row => <Choice row={row} />}
          </Windowed>
          {view.more && <button className="small" type="button" onClick={() => send({ queue: "olderRuns" })}>{view.more}</button>}
        </div>
      </aside>
      {view.selected ? <Inspector key={view.selected.id} row={view.selected} metrics={view.metrics} /> : <p className="none">No jobs match this selection.</p>}
      {view.stop && <Stop prompt={view.stop} />}
    </section>
  );
}

function Choice({ row }: { row: JobChoice }) {
  const [menu, setMenu] = useState<PriorityPopup>();
  const button = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (row.picked) button.current?.scrollIntoView({ block: "nearest" });
  }, [row.picked]);
  const open = () => send({ jobs: { inspect: { id: row.id } } });
  return (
    <>
      {row.group && <h4 className="experiment-group">{row.group}</h4>}
      <button ref={button} type="button" className={"job-choice hue-" + row.hue} title={row.about}
        aria-pressed={row.picked} onClick={open} onContextMenu={event => {
          if (!row.priority) return;
          event.preventDefault();
          open();
          setMenu({ at: { x: event.clientX, y: event.clientY }, target: row.id, field: row.priority, expected: row.expected });
        }}>
        <span className="job-tile">{row.displayId}</span>
        <span className="identity">
          <span><b>{row.name}</b><small className={row.look}>{row.status}</small></span>
          <span><small>{row.machine}</small><small>{row.cores}</small><Priority hue={row.priorityHue} /><small>{row.progress}</small></span>
        </span>
      </button>
      {menu && <PriorityMenu {...menu} close={() => setMenu(undefined)} />}
    </>
  );
}

const symbols = [
  "M8 1.5a6.5 6.5 0 1 1 0 13a6.5 6.5 0 1 1 0-13M8 4v4l3 1.5",
  "M3 3h10v10H3zM6 6h4v4H6zM6 1v2m4 0V1M6 13v2m4 0v-2M1 6h2m0 4H1m12 0h2m0-4h-2",
  "M1 4h14v7H1zM4 7v1m4 0V7m4 0v1M4 11v2m4 0v-2m4 0v2",
  "M1 8h3l2-6l3 12l2-9l2 3h2",
  "M3 14V2c4-3 6 3 10 0v7c-4 3-6-3-10 0",
];

function Inspector({ row, metrics }: { row: Row; metrics: JobsView["metrics"] }) {
  return (
    <article className={"inspector hue-" + row.hue}>
      <div className="job-heading">
        <span className="job-tile" title={row.about}>{row.displayId}</span>
        <div><h2>{row.name} <small className={row.look}>{row.status}</small></h2><small>{row.subtitle} · {row.machine}</small></div>
        <button type="button" className="small" onClick={() => send({ show: { page: "queue" } })}>Timeline ↗</button>
      </div>
      <div className="metrics">
        {metrics.map(({ title, value, context, priority }, index) => (
          <div key={title} title={index === 0 ? row.timeHint : context}>
            <h4><svg className="icon" viewBox="0 0 16 16" aria-hidden="true"><path d={symbols[index]} /></svg>{title}</h4>
            {priority === null ? <b>{value}</b> : <b className={"priority-label priority-" + priority}><Priority hue={priority} />{value}</b>}
            <small>{context}</small>
          </div>
        ))}
      </div>
      {row.detail && <JobDetail job={row.id} archive={row.archive} detail={row.detail} />}
    </article>
  );
}
