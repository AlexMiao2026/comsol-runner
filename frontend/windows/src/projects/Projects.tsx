import { Fragment } from "react";
import type { ProjectFilter, ProjectMode, ProjectsView } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { Priority } from "../shared/Priority";
import { Search } from "../shared/Search";
import { Usage } from "../shared/Usage";
import { send } from "../shared/runner";
import "./projects.css";

const filters: Record<ProjectFilter, string> = {
  all: "All projects", running: "Running", queued: "Queued", failed: "Failed", idle: "Idle",
};
const modes: Record<ProjectMode, string> = { all: "All", active: "Active", queued: "Queued", finished: "Finished" };

function Mark({ hue }: { hue: number }) {
  return <span className={"project-icon hue-" + hue}><Icon shape="projects" /></span>;
}

export function Projects({ view }: { view: ProjectsView }) {
  const item = view.selected;
  return (
    <section id="page-projects" className="page" aria-label="Projects">
      <aside className="project-list">
        <Search text={view.query} hint="Find projects" label="Find projects" find={text => send({ projects: { find: { text } } })} />
        <div className="project-filters">
          <select id="project-filter" aria-label="Project status" value={view.filter}
            onChange={event => send({ projects: { filter: { filter: event.currentTarget.value as ProjectFilter } } })}>
            {Object.entries(filters).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
          </select>
          <button id="project-sort" className="plain" title="Reverse project order" onClick={() => send({ projects: "sort" })}>{view.sort}</button>
        </div>
        <div id="project-options">
          {view.choices.map(p => (
            <button key={p.name} title={p.name} className={"project-choice hue-" + p.hue} aria-pressed={p.name === item?.name}
              onClick={() => send({ projects: { pick: { name: p.name } } })}>
              <Mark hue={p.hue} /><span className="project-item"><b>{p.name}</b><small>{p.summary}</small></span>
              {p.issue ? <small className="issue">{p.issue}</small> : <Icon shape="chevron" />}
            </button>
          ))}
        </div>
      </aside>
      {item ? <div className="project-body" key={item.name}>
        <article className="project-card">
          <div className="project-heading">
            <div className="project-identity"><Mark hue={item.hue} /><div><h3>{item.name}</h3><small>{item.about}</small></div></div>
            <div className="buttons">
              <button onClick={() => send({ projectQueue: { name: item.name } })}>View queue <span aria-hidden="true">↗</span></button>
              <button id="project-files" onClick={() => send({ projectFiles: { name: item.name } })}>View files <span aria-hidden="true">↗</span></button>
            </div>
          </div>
          <div className="project-metrics">{item.counts.map(c =>
            <div key={c.label} className={c.look}><small>{c.label}</small><b>{c.value}</b></div>)}</div>
        </article>
        <article className="project-jobs">
          <div className="project-job-head"><h3>Jobs</h3><div className="job-modes" role="group" aria-label="Jobs in this project">
            {Object.entries(modes).map(([key, label]) => <button key={key} aria-pressed={item.mode === key}
              onClick={() => send({ projects: { runs: { mode: key as ProjectMode } } })}>{label}</button>)}
          </div></div>
          {item.runs.length > 0 ? <div className="project-columns" id="project-columns">
            <span>Job</span><span>Platform</span><span>CPU</span><span>Priority</span><span>Status</span><span>Elapsed</span>
          </div> : <p className="none" id="project-no-runs">No matching jobs.</p>}
          {item.runs.map(run => <Fragment key={run.id}>
            {run.group && <h4 className="experiment-group">{run.group}</h4>}
            <button className="project-columns run-link" title={run.about}
              onClick={() => send({ jobs: { inspect: { id: run.id } } })}>
              <span className="project-job-name"><b className={"job-number hue-" + run.hue}>{run.badge}</b><span>{run.name}</span></span>
              <span className="run-platform">{run.machine}</span><span className="run-cores">{run.cpu}</span>
              <span className="run-level"><Priority hue={run.priorityHue} /> {run.priority}</span>
              <span className={"run-state " + run.look}>{run.status}</span><span className="run-elapsed">{run.elapsed}</span>
              <Icon shape="chevron" />
            </button>
          </Fragment>)}
          {item.more && <button onClick={() => send({ queue: "olderRuns" })}>{item.more}</button>}
        </article>
        <Usage storage={item.storage} />
      </div> : <p className="none" id="no-projects">No matching projects.</p>}
    </section>
  );
}
