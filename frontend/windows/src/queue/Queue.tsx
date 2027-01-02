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
      <Summary paused={view.paused} finish={view.finish} />
      <div className="timeline-card">
        <div className="timeline-heading tools">
          <h2>Run timeline</h2>
          <Filters timeline projects={view.timelineProjects} counts={view.timelineCounts} find={view.timelineFind} />
          <TimelineControls options={options} schedule={view.schedule} />
        </div>
        <Schedule schedule={view.schedule} options={options} hasBulk={!!view.bulk} />
      </div>
      <div className="tools">
        <h2>Job queue</h2>
        <Filters projects={view.projects} counts={view.counts} find={view.find} />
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

type FilterProps = Pick<QueueView, "projects" | "counts" | "find"> & { timeline?: boolean };

const Filters = memo(function Filters({ projects, counts, find, timeline }: FilterProps) {
  const label = timeline ? "Timeline" : "Queue";
  const picked = counts.find(count => count.picked);
  const project = projects.find(item => item.choice.picked)?.choice.name ?? "";
  return (
    <>
      <label className="projects">
        <Icon shape="folder" />
        <select aria-label={label + " project"} title={project || "All projects"} value={project}
          onChange={event => {
            const name = event.currentTarget.value;
            act(timeline ? { timelineProject: { name } } : { project: { name } });
          }}>
          <option value="">All projects</option>
          {projects.map(({ choice }) => <option key={choice.name} value={choice.name}>{choice.name}</option>)}
        </select>
      </label>
      <select className="state-picker" aria-label={label + " state"} value={picked?.look ?? ""}
        onChange={event => {
          const choice = counts.find(count => count.look === event.currentTarget.value) ?? picked;
          if (choice) act(timeline ? { timelineLook: { look: choice.look } } : { look: { look: choice.look } });
        }}>
        <option value="">All states</option>
        {counts.map(({ look, word, jobs }) =>
          <option key={look} value={look}>{word[0]!.toUpperCase() + word.slice(1)} ({jobs})</option>)}
      </select>
      <label className="find"><Icon shape="search" />
        <Search text={find} hint={timeline ? "Find runs" : "Find jobs"} label={label + " search"}
          find={text => act(timeline ? { timelineFind: { text } } : { find: { text } })} />
      </label>
    </>
  );
});

const Summary = memo(function Summary({ paused, finish }: Pick<QueueView, "paused" | "finish">) {
  return (
    <div className="queue-heading tools">
      <h2>Queen</h2>
      <button type="button" className="pause" aria-pressed={paused}
        title={[finish, paused ? "Let the queue go on" : "Start nothing new. Running jobs go on."].join("\n")}
        onClick={() => act({ pause: { paused: !paused } })}>
        <Icon shape={paused ? "running" : "paused"} />
        {paused ? "Resume queue" : "Pause queue"}
      </button>
    </div>
  );
});
