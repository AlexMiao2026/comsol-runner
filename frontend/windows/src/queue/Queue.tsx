import { useEffect } from "react";
import type { Count, QueueView, TimelineOptions } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { Search } from "../shared/Search";
import { act } from "../shared/jobAction";
import { Actions, Stop } from "../shared/JobControls";
import { cancelGesture, highlight } from "./drag";
import { List } from "./List";
import "./queue.css";
import { Schedule, TimelineControls } from "./Schedule";

/** Queue status and actual runs above the waiting and ended jobs. */
export function Queue({ view, options }: { view: QueueView; options: TimelineOptions }) {
  useEffect(() => cancelGesture, []);
  const project = view.projects.find(item => item.choice.picked)?.choice.name ?? "";
  return (
    <section className="page" id="queue" aria-label="Queen"
      onPointerOver={(event) => highlight(event.target)} onPointerLeave={() => highlight(null)}
      onFocus={(event) => highlight(event.target)} onBlur={() => highlight(null)}>
      <div className="queue-heading tools">
        <h2>Queen</h2>
        <label className="projects">
          <Icon shape="folder" />
          <select aria-label="Project" title={project || "All projects"} value={project}
            onChange={event => act({ project: { name: event.currentTarget.value } })}>
            <option value="">All projects</option>
            {view.projects.map(({ choice }) => <option key={choice.name} value={choice.name}>{choice.name}</option>)}
          </select>
        </label>
        <button type="button" className="pause" aria-pressed={view.paused}
          title={[view.finish, view.paused ? "Let the queue go on" : "Start nothing new. Running jobs go on."].join("\n")}
          onClick={() => act({ pause: { paused: !view.paused } })}>
          <Icon shape={view.paused ? "running" : "paused"} />
          {view.paused ? "Resume queue" : "Pause queue"}
        </button>
      </div>
      <div id="counts" role="group" aria-label="Jobs by state">
        {view.counts.map(count => <CountButton key={count.look} count={count} />)}
      </div>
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

function CountButton({ count: { look, jobs, word, picked } }: { count: Count }) {
  return (
    <button type="button" className={`count ${look}`} aria-pressed={picked} title={picked ? "Clear filter" : `Show ${word} jobs`} onClick={() => act({ look: { look } })}>
      <Icon shape={look} />
      <span>{word}</span><b>{jobs}</b>
    </button>
  );
}
