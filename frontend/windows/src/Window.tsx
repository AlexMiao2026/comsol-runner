import { useEffect, useState } from "react";
import { Files } from "./files/Files";
import { Queue } from "./queue/Queue";
import { Settings } from "./settings/Settings";
import type { Lost, Note, Page, View } from "./shared/contract";
import { attach, send } from "./shared/runner";

/** The frame around the pages: their names, the time, whether the engine answers, and the note after a change. */
export function Window() {
  const [view, setView] = useState<View>();
  useEffect(() => attach(setView), []);
  if (!view) return null;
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
        {view.example && <p className="example">Example</p>}
        <p id="live" className={view.lost ? "lost" : ""}>{view.clock}</p>
      </header>
      {view.lost && <LostLine lost={view.lost} />}
      <main>{view.page && <PageOf page={view.page} />}</main>
      <div id="toast" role="status">{view.note && <NoteLine note={view.note} />}</div>
    </>
  );
}

function PageOf({ page }: { page: Page }) {
  if ("queue" in page) return <Queue view={page.queue} />;
  if ("files" in page) return <Files view={page.files} />;
  return <Settings view={page.settings} />;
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
