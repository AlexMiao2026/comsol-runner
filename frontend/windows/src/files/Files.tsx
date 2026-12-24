import { useLayoutEffect, useRef } from "react";
import type { Cleaning, CleanPreview, Column, Contents, FilesIntent, FilesView, FolderRow } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { send } from "../shared/runner";
import { Search } from "../shared/Search";
import { Tick } from "../shared/Tick";
import { useWidth } from "../shared/useWidth";
import "./files.css";

const act = (intent: FilesIntent) => send({ files: intent });

/** The page Files: a row for each folder with the size of every kind of file. */
export function Files({ view }: { view: FilesView }) {
  const kinds = view.columns.filter((column) => column.order !== "all");
  const [bar, width] = useWidth<HTMLDivElement>();
  const { cleaning } = view;
  return (
    <section className="page" id="files" aria-label="Files">
      <div className="summary">
        <p className="headline"><b>{view.total}</b> in {view.folders}<span>{view.free}</span></p>
        <Search text={view.find} hint="Find a folder" label="Find folders by name, project or agent" find={(text) => act({ find: { text } })} />
        <select aria-label="Project" value={view.projects.findIndex((choice) => choice.picked)} onChange={(event) => act({ project: { name: Number(event.target.value) ? event.target.selectedOptions[0]?.text ?? null : null } })}>
          {view.projects.map((choice, i) => <option key={choice.name} value={i}>{choice.name}</option>)}
        </select>
      </div>
      <div id="shares" ref={bar} aria-hidden="true">
        {kinds.map((kind) => (
          <i key={kind.order} className={`kind-${kind.order}`} style={{ flexGrow: Math.max(kind.share, 0.0015) }} title={`${kind.name}: ${kind.size}`}>
            <i className="goes" style={{ width: `${kind.marked * 100}%` }} />
            {kind.share * width > kind.shareRoom && <span>{kind.shareText}</span>}
          </i>
        ))}
      </div>
      <div className="table" id="folder-table" role="table" aria-label="Folders">
        <div className="cells head" role="row">
          <div className="c-tick" role="columnheader">
            <Tick disabled={!cleaning.canTickAll} aria-label="Tick all shown finished folders"
              checked={cleaning.allTicked} mixed={cleaning.partlyTicked}
              onChange={(event) => act({ tickAll: { picked: event.currentTarget.checked } })} />
          </div>
          <div className="c-name" role="columnheader">
            <button type="button" id="by-time" aria-pressed={view.newestFirst} onClick={() => act({ sort: { order: "newest" } })}>{view.head}</button>
          </div>
          {view.columns.map((column) => <Heading key={column.order} column={column} />)}
        </div>
        {view.rows.map((row) => <Folder key={row.id} row={row} kinds={kinds} />)}
        {view.unfinishedHead && <p className="part-note">{view.unfinishedHead}</p>}
        {view.unfinished.map((row) => <Folder key={row.id} row={row} kinds={kinds} />)}
        {view.nothing && <p className="none">{view.nothing}</p>}
      </div>
      <Clean view={cleaning} />
    </section>
  );
}

function Heading({ column: { order, name, about, size, sorted } }: { column: Column }) {
  const title = [about && `${name}: ${about}.`, "Click to put the largest first."].filter(Boolean).join(" ");
  return (
    <div role="columnheader" className={order === "all" ? "c-all" : ""}>
      <button type="button" title={title} aria-pressed={sorted} onClick={() => act({ sort: { order } })}>
        <i className={`key kind-${order}`} />
        <b>{name}</b>
        <small>{size}</small>
      </button>
    </div>
  );
}

function Folder({ row, kinds }: { row: FolderRow; kinds: Column[] }) {
  const open = () => act({ open: { folder: row.id } });
  return (
    <div className={`row ${row.inside ? "opened" : ""} ${row.ticked ? "ticked" : ""}`} role="row">
      <div className="cells" onClick={(event) => { if (!(event.target as Element).closest("button, input")) open(); }}>
        <div className="c-tick" role="cell">
          <Tick aria-label={`Tick ${row.id}, ${row.name}`} checked={row.ticked} disabled={!row.selectable}
            onChange={(event) => act({ tick: { folder: row.id, picked: event.currentTarget.checked } })} />
        </div>
        <div className="c-name" role="cell">
          <button type="button" className="name" aria-expanded={Boolean(row.inside)} onClick={open}>
            <Icon shape="folder" className="folder" />
            <b>{row.name}</b>
            <small>{row.about}</small>
          </button>
        </div>
        {row.sizes.map(({ text, part, marked }, i) => (
          <div key={i} role="cell" className={marked ? "size goes" : text ? "size" : "size nil"}>
            <span>{text || "–"}</span>
            <span className="meter"><i className={`kind-${kinds[i]?.order}`} style={{ width: `${part * 100}%` }} /></span>
          </div>
        ))}
        <div className="c-all" role="cell">{row.all}</div>
      </div>
      {row.inside && <Inside folder={row.id} inside={row.inside} kinds={kinds} />}
    </div>
  );
}

/** The files stand in the column of their kind. */
function Inside({ folder, inside: { path, kinds: lists, message }, kinds }: { folder: string; inside: Contents; kinds: Column[] }) {
  const inside = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    inside.current?.closest(".row")?.scrollIntoView({ block: "nearest" });
  }, []);
  return (
    <div className="inside" ref={inside}>
      <div className="path">
        <code>{path}</code>
        <button type="button" className="small" onClick={() => act({ reveal: { folder } })}>Open folder</button>
        {message && <p role="status">{message}</p>}
      </div>
      {lists.map(({ files, marked }, i) => (
        <ul key={i} className={marked ? "goes" : ""} aria-label={kinds[i]?.name}>
          {files.length > 0 && <li className="inside-kind">{kinds[i]?.name}</li>}
          {files.map(({ name, times, size }) => (
            <li key={name}><span>{name}{times && <small> {times}</small>}</span><small>{size}</small></li>
          ))}
        </ul>
      ))}
    </div>
  );
}

function Clean({ view }: { view: Cleaning }) {
  return (
    <footer id="cleaning" aria-label="Clean folders">
      <p>{view.text}</p>
      {view.kinds.length > 0 && <>
        <div className="kinds" role="group" aria-label="Kinds of files to delete">
          {view.kinds.map(({ order, size, name, picked, enabled }) => (
            <button type="button" key={order} className="kind" aria-pressed={picked} disabled={!enabled}
              onClick={() => act({ kind: { order, picked: !picked } })}>
              <i className={`key kind-${order}`} />{name}<small>{size}</small>
            </button>
          ))}
        </div>
        {view.warning && <div>
          <p className="warn">{view.warning}</p>
          <label className="check">
            <Tick checked={view.unfetched} onChange={(event) => act({ unfetched: { include: event.currentTarget.checked } })} />
            Include uncollected results
          </label>
        </div>}
        <div className="buttons">
          <button type="button" className="plain" onClick={() => act({ tickAll: { picked: false } })}>Untick all</button>
          <button type="button" disabled={!view.canPreview} onClick={() => act("preview")}>Preview</button>
        </div>
      </>}
      {view.busy && <p role="status">{view.busy}</p>}
      {view.error && <p className="bad" role="alert">{view.error}</p>}
      {view.preview && <Preview key={view.preview.confirmation} preview={view.preview} />}
    </footer>
  );
}

function Preview({ preview: { summary, notes, files, confirmation } }: { preview: CleanPreview }) {
  const result = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    result.current?.focus();
  }, []);
  return (
    <section ref={result} tabIndex={-1} className="manifest" aria-label="Deletion preview">
      <div>
        <strong>{summary}</strong>
        {notes.map((line, i) => <p key={i} className="warn">{line}</p>)}
        {files.length > 0 && <ul tabIndex={0} aria-label="Files to delete">
          {files.map((name, i) => <li key={i}><code>{name}</code></li>)}
        </ul>}
      </div>
      {confirmation !== null && (
        <button type="button" className="solid danger" onClick={() => act({ delete: { confirmation } })}>
          Delete listed files
        </button>
      )}
    </section>
  );
}
