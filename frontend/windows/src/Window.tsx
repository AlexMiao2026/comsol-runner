import { useEffect, useState } from "react";
import { Files } from "./files/Files";
import { Jobs } from "./jobs/Jobs";
import { Queue } from "./queue/Queue";
import { TimelineControls } from "./queue/Schedule";
import { Settings } from "./settings/Settings";
import type { Lost, Note, Page, View, TimelineOptions } from "./shared/contract";
import { attach, send } from "./shared/runner";

/** The frame around the pages: their names, the time, whether the engine answers, and the note after a change. */
export function Window() {
  const [view, setView] = useState<View>();
  useEffect(() => attach(setView), []);
  if (!view) return null;
  const queen = view.page && "queue" in view.page ? view.page.queue : null;
  return (
    <>
      <header className="top">
        <h1>
          <svg viewBox="0 0 20 16" aria-hidden="true">
            <rect x="0" y="1" width="12" height="6" rx="1.5" />
            <rect x="13.5" y="1" width="6.5" height="6" rx="1.5" />
            <rect x="0" y="9" width="6.5" height="6" rx="1.5" />
            <rect x="8" y="9" width="12" height="6" rx="1.5" />
          </svg>
          COMSOL runner
        </h1>
        <nav aria-label="Pages">
          {view.tabs.map(({ page, choice }) => (
            <button key={page} type="button" aria-current={choice.picked ? "page" : undefined} onClick={() => {
              if (!choice.picked) window.scrollTo(0, 0);
              send({ show: { page } });
            }}>
              {choice.name}
            </button>
          ))}
        </nav>
        {queen ? <TimelineControls options={view.timelineOptions} schedule={queen.schedule} /> : <>
          {view.example && <p className="example">Example</p>}
          <p id="live" className={view.lost ? "lost" : ""}>{view.clock}</p>
        </>}
      </header>
      {view.lost && <LostLine lost={view.lost} />}
      <main>{view.page && <PageOf page={view.page} timelineOptions={view.timelineOptions} />}</main>
      {queen && view.example && <footer className="sample-data"><b>Preview</b> Sample data</footer>}
      <div id="toast" role="status">{view.note && <NoteLine note={view.note} />}</div>
    </>
  );
}

function PageOf({ page, timelineOptions }: { page: Page; timelineOptions: TimelineOptions }) {
  if ("queue" in page) return <Queue view={page.queue} options={timelineOptions} />;
  if ("jobs" in page) return <Jobs view={page.jobs} />;
  if ("files" in page) return <Files view={page.files} />;
  return <Settings view={page.settings} timelineOptions={timelineOptions} />;
}

function LostLine({ lost }: { lost: Lost }) {
  return (
    <div id="lost">
      <p>{lost.text}</p>
      {lost.start && <button type="button" className="small" onClick={() => send("startEngine")}>{lost.start}</button>}
    </div>
  );
}

function NoteLine({ note }: { note: Note }) {
  const number = note.undo;
  return (
    <p className={note.bad ? "bad" : ""}>
      {note.text}
      {number !== null && <button key={number} type="button" className="small" onClick={() => send({ undo: { number } })}>Undo</button>}
    </p>
  );
}
