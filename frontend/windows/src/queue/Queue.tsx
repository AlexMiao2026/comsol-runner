import { memo, useEffect } from "react";
import type { QueueView, TimelineOptions } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { Search } from "../shared/Search";
import { act } from "../shared/jobAction";
import { Actions, Stop } from "../shared/JobControls";
import { cancelGesture, highlight } from "./drag";
import { List } from "./List";
import "./queue.css";
import { Schedule, TimelineControls } from "./Schedule";

export function Queue({ view, options }: { view: QueueView; options: TimelineOptions }) {
  useEffect(() => cancelGesture, []);
  return (
    <section className="page" id="queue" aria-label="Queen"
      onPointerOver={(event) => highlight(event.target)} onPointerLeave={() => highlight(null)}
      onFocus={(event) => highlight(event.target)} onBlur={() => highlight(null)}>
      <Summary projects={view.projects} paused={view.paused} finish={view.finish} counts={view.counts} />
      <div className="timeline-card">
        <div className="timeline-heading"><h2>Run timeline</h2>
          <TimelineControls options={options} schedule={view.schedule} />
        </div>
        <Schedule schedule={view.schedule} options={options} hasBulk={!!view.bulk} />
      </div>
      <div className="tools">
        <h2>Job queue</h2>
        <label className="find"><Icon shape="search" />
          <Search text={view.find} hint="Find jobs" label="Find jobs by name, file or value" find={text => act({ find: { text } })} />
        </label>
      </div>
      {view.bulk && (
        <div id="bulk" className="foot" role="group" aria-label="Ticked jobs">
          <b>{view.bulk.text}</b>
          <Actions controls={view.bulk.controls}>
            <button className="plain small" type="button" onClick={() => act({ tickAll: { ticked: false } })}>Untick all</button>
          </Actions>
        </div>
      )}
      <List view={view} />
      {view.stop && <Stop prompt={view.stop} />}
      <div id="drop" role="status" hidden={!view.preview} data-ready={view.preview?.ready}
        data-id={view.preview?.id} data-anchor={view.preview?.anchor} data-after={view.preview?.after}>
        {view.preview && <>
          <b>{view.preview.title}</b>
          <span className={view.preview.bad ? "bad" : ""}>{view.preview.text}</span>
          {view.preview.warning && <small className="warn">{view.preview.warning}</small>}
          {view.preview.ready && <small>Release to apply · Esc to cancel</small>}
        </>}
      </div>
      <i id="drop-line" aria-hidden="true" hidden />
    </section>
  );
}

const Summary = memo(function Summary({ projects, paused, finish, counts }: Pick<QueueView, "projects" | "paused" | "finish" | "counts">) {
  const picked = counts.find(count => count.picked);
  const project = projects.find(item => item.choice.picked)?.choice.name ?? "";
  return (
    <div className="queue-heading tools">
      <h2>Queen</h2>
      <label className="projects">
        <Icon shape="folder" />
        <select aria-label="Project" title={project || "All projects"} value={project}
          onChange={event => act({ project: { name: event.currentTarget.value } })}>
          <option value="">All projects</option>
          {projects.map(({ choice }) => <option key={choice.name} value={choice.name}>{choice.name}</option>)}
        </select>
      </label>
      <select id="counts" aria-label="Jobs by state" value={picked?.look ?? ""}
        onChange={event => {
          const choice = counts.find(count => count.look === event.currentTarget.value) ?? picked;
          if (choice) act({ look: { look: choice.look } });
        }}>
        <option value="">All states</option>
        {counts.map(({ look, word, jobs }) =>
          <option key={look} value={look}>{word[0]!.toUpperCase() + word.slice(1)} ({jobs})</option>)}
      </select>
      <button type="button" className="pause" aria-pressed={paused}
        title={[finish, paused ? "Let the queue go on" : "Start nothing new. Running jobs go on."].join("\n")}
        onClick={() => act({ pause: { paused: !paused } })}>
        <Icon shape={paused ? "running" : "paused"} />
        {paused ? "Resume queue" : "Pause queue"}
      </button>
    </div>
  );
});
