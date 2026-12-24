import { useEffect } from "react";
import type { Count, QueueView, TimelineOptions } from "../shared/contract";
import { send } from "../shared/runner";
import { Search } from "../shared/Search";
import { act } from "../shared/jobAction";
import { Actions, Stop } from "../shared/JobControls";
import { cancelGesture, highlight } from "./drag";
import { List } from "./List";
import "./queue.css";
import { Schedule } from "./Schedule";

/** Queue status and actual runs above the waiting and ended jobs. */
export function Queue({ view, options }: { view: QueueView; options: TimelineOptions }) {
  useEffect(() => cancelGesture, []);
  return (
    <section className="page" id="queue" aria-label="Queen"
      onPointerOver={(event) => highlight(event.target)} onPointerLeave={() => highlight(null)}
      onFocus={(event) => highlight(event.target)} onBlur={() => highlight(null)}>
      <div className="summary">
        <div id="counts" role="group" aria-label="Jobs by state">
          {view.counts.map((count) => <CountButton key={count.look} count={count} />)}
        </div>
        <p id="finish" className={view.paused ? "warn" : ""}>{view.finish}</p>
        <button type="button" title={view.paused ? "Let the queue go on" : "Start nothing new. Running jobs go on."} onClick={() => act({ pause: { paused: !view.paused } })}>
          {view.paused ? "Resume queue" : "Pause queue"}
        </button>
      </div>
      <Schedule schedule={view.schedule} options={options} />
      {view.bulk ? (
        <div id="bulk" className="foot" role="group" aria-label="Ticked jobs">
          <b>{view.bulk.text}</b>
          <Actions controls={view.bulk.controls}>
            <button className="plain small" type="button" onClick={() => act({ tickAll: { ticked: false } })}>Untick all</button>
          </Actions>
        </div>
      ) : (
        <div className="tools">
          <h2>Job queue</h2>
          <button className="small plain" type="button" onClick={() => send({ jobs: { browse: { finished: false } } })}>All jobs ↗</button>
          <div id="projects" role="group" aria-label="Projects">
            {view.projects.map(({ choice }) => (
              <button key={choice.name} type="button" className="project" aria-pressed={choice.picked} title={`Show only ${choice.name}`} onClick={() => act({ project: { name: choice.name } })}>
                {choice.name}
              </button>
            ))}
          </div>
          <p className="hint">Drag the dots to reorder. Right-click a job for options.</p>
          <Search text={view.find} hint="Find a name, file or value" label="Find jobs by name, file or value" find={(text) => act({ find: { text } })} />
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
    <button type="button" className={`count ${look}`} aria-pressed={picked} title={`Show only what is ${word}`} onClick={() => act({ look: { look } })}>
      <b>{jobs}</b>
      {word}
    </button>
  );
}
