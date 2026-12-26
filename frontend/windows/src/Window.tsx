import { memo, useEffect, useState } from "react";
import { Files } from "./files/Files";
import { Projects } from "./projects/Projects";
import { Jobs } from "./jobs/Jobs";
import { Queue } from "./queue/Queue";
import { Rail } from "./shared/Rail";
import { Settings } from "./settings/Settings";
import type { Lost, Note, Page, View, TimelineOptions } from "./shared/contract";
import { attach, send } from "./shared/runner";

/** The frame around the pages: their names, the time, whether the engine answers, and the note after a change. */
export function Window() {
  const [view, setView] = useState<View>();
  useEffect(() => attach(setView), []);
  if (!view) return null;
  const tab = view.tabs.find(t => t.choice.picked);
  return (
    <>
      <Rail data={view.sidebar} tabs={view.tabs} live={view.clock} example={view.example} />
      <div className="workspace">
        {tab && tab.page !== "queue" && <h2>{tab.choice.name}</h2>}
        {view.lost && <LostLine lost={view.lost} />}
        <main>{view.page && <PageOf page={view.page} timelineOptions={view.timelineOptions} />}</main>
        <div id="toast" role="status">{view.note && <NoteLine note={view.note} />}</div>
      </div>
    </>
  );
}

const PageOf = memo(function PageOf({ page, timelineOptions }: { page: Page; timelineOptions: TimelineOptions }) {
  if ("queue" in page) return <Queue view={page.queue} options={timelineOptions} />;
  if ("jobs" in page) return <Jobs view={page.jobs} />;
  if ("projects" in page) return <Projects view={page.projects} />;
  if ("files" in page) return <Files view={page.files} />;
  return <Settings key={page.settings.visit} view={page.settings} timelineOptions={timelineOptions} />;
});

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
