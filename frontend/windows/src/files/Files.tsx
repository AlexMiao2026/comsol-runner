import { memo, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import type { Cleaning, CleanPreview, File, FilesIntent, FilesView, FolderRow, Order } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { send } from "../shared/runner";
import { Search } from "../shared/Search";
import { Tick } from "../shared/Tick";
import { Windowed } from "../shared/Windowed";
import { Usage } from "../shared/Usage";
import { List } from "./List";
import "./files.css";

const act = (intent: FilesIntent) => send({ files: intent });
const tick = (folder: string, picked: boolean) => act({ tick: { folder, picked } });
const hues = ["kind-original", "kind-results", "kind-model", "kind-logs", "kind-other"];

function Glyph({ name }: { name: "copy" | "trash" | "file" | "reveal" }) {
  const paths = {
    copy: "M2 10V2h8v2M6 6h8v8H6z",
    trash: "M2 4h12M6 4V2h4v2M4 4l.6 10h6.8L12 4M7 7v4m2-4v4",
    file: "M3 1h6l4 4v10H3ZM9 1v4h4M6 8h4m-4 3h4",
    reveal: "M7 13H1V3h5l2 2h6v3M9 14l5-5m-4 0h4v4",
  };
  return <svg className={"icon " + (name === "file" ? "leaf file-icon" : "")} viewBox="0 0 16 16" aria-hidden="true"><path d={paths[name]} /></svg>;
}

export function Files({ view }: { view: FilesView }) {
  const { cleaning } = view;
  const sort = (order: Order, label: string) => (
    <button className="plain" aria-pressed={view.sort === order} onClick={() => act({ sort: { order } })}>
      {label} {view.sort !== order ? "↕" : view.descending ? "↓" : "↑"}
    </button>
  );
  return (
    <section className="page" id="files" aria-label="Files">
      <Usage storage={view.storage} />
      <Tools view={view} />
      {view.list ? <List data={view.list} cleaning={cleaning} /> : <div className="table file-table">
        <div className="head file-head">
          <Tick disabled={!cleaning.canTickAll} aria-label="Select all listed finished files"
            checked={cleaning.allTicked} mixed={cleaning.partlyTicked}
            onChange={(event) => act({ tickAll: { picked: event.currentTarget.checked } })} />
          <div>{sort("name", "Name")} <small>{view.folders}</small></div>
          {sort("all", "Size")}
          <span>Show in folder</span>
        </div>
        <Tree rows={view.rows} />
        {view.unfinishedHead && <p className="file-note"><small>{view.unfinishedHead}</small></p>}
        <Tree rows={view.unfinished} />
        {view.nothing && <p className="none">{view.nothing}</p>}
      </div>}
      {cleaning.preview && <Preview key={cleaning.preview.confirmation} preview={cleaning.preview} />}
    </section>
  );
}

function Tools({ view }: { view: FilesView }) {
  const c = view.cleaning;
  return <>
    <div className="file-tools">
      <div className="file-info">
        <b>{c.text}</b><small title={view.free}>{c.size}</small>
        {c.paths && <button className="plain clear" onClick={() => act({ tickAll: { picked: false } })}>Clear</button>}
      </div>
      <Search text={view.find} hint="Find jobs or files" label="Find jobs or files" find={(text) => act({ find: { text } })} />
      <select aria-label="Project" value={view.projects.findIndex((choice) => choice.picked)}
        onChange={(e) => act({ project: { name: Number(e.target.value) ? e.target.selectedOptions[0]?.text ?? null : null } })}>
        {view.projects.map((choice, i) => <option key={choice.name} value={i}>{choice.name}</option>)}
      </select>
      <div role="group" aria-label="File view" className="file-layout">
        <button aria-pressed={!!view.list} onClick={() => act({ layout: { list: true } })}>List</button>
        <button aria-pressed={!view.list} onClick={() => act({ layout: { list: false } })}>Tree</button>
      </div>
      <details className="file-options">
        <summary aria-label="File options" title="Storage, sorting and file kinds">•••</summary>
        <div>
          <b>{view.total} in job folders</b><small>{view.free}</small>
          <b>Folder tree</b>
          <button className="plain" onClick={() => act({ sort: { order: "newest" } })}>Newest first</button>
          {view.columns.map((column) => <button key={column.order} className="plain" title={column.about}
            aria-pressed={column.sorted} onClick={() => act({ sort: { order: column.order } })}>
            Sort by {column.name} · {column.size}</button>)}
          {c.kinds.length > 0 && <b>Limit selection to</b>}
          {c.kinds.map((k) => <label key={k.order}><Tick checked={k.picked} disabled={!k.enabled}
            onChange={() => act({ kind: { order: k.order, picked: !k.picked } })} />{k.name} · {k.size}</label>)}
        </div>
      </details>
      <div className="file-actions">
        <Copy key={c.paths} cleaning={c} />
        <button className="danger" disabled={!c.canPreview} onClick={() => act("preview")}><Glyph name="trash" />Remove</button>
      </div>
    </div>
    {(c.busy || c.error || c.active || c.warning) && <div className="file-note">
      {c.active && <small>{c.active}</small>}
      {c.warning && <><small className="warn">{c.warning}</small>
        <label><Tick checked={c.unfetched} onChange={(e) => act({ unfetched: { include: e.currentTarget.checked } })} /> Include uncollected results</label>
      </>}
      {c.busy && <small role="status">{c.busy}</small>}
      {c.error && <span role="alert" className="bad">{c.error}</span>}
    </div>}
  </>;
}

function Copy({ cleaning }: { cleaning: Cleaning }) {
  const [copied, setCopied] = useState(false);
  const [manual, setManual] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(cleaning.paths);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2200);
    } catch {
      setManual(true);
    }
  };
  return <>
    {manual && <textarea autoFocus onFocus={(e) => e.currentTarget.select()} onBlur={() => setManual(false)}
      aria-label="Press Ctrl+C to copy the selected paths" readOnly value={cleaning.paths} />}
    <button disabled={!cleaning.paths} onClick={copy}><Glyph name="copy" />{copied ? "Copied" : "Copy path"}</button>
  </>;
}

function Reveal({ id, path }: { id: string; path: string }) {
  return <button className="file-reveal" title={"Show in folder · " + path} aria-label={"Show in folder · " + id}
    onClick={() => act({ reveal: { folder: id } })}><Glyph name="reveal" /></button>;
}

type Node = File | FolderRow;
const nodeKey = (node: Node) => "key" in node ? node.key : node.id;
const nodeHeight = (node: Node) => "key" in node ? 35 : 42;
const Tree = memo(function Tree({ rows }: { rows: FolderRow[] }) {
  const nodes = useMemo(() => {
    const result: Node[] = [];
    for (const row of rows) {
      result.push(row);
      for (const kind of row.inside?.kinds ?? []) for (const file of kind.files) result.push(file);
    }
    return result;
  }, [rows]);
  return <Windowed items={nodes} itemKey={nodeKey} estimate={nodeHeight}>
    {node => "key" in node ? <Entry file={node} /> : <Folder row={node} />}
  </Windowed>;
});

function Folder({ row }: { row: FolderRow }) {
  const line = useRef<HTMLDivElement>(null);
  const expanded = row.inside !== null;
  useLayoutEffect(() => {
    if (expanded && line.current?.matches(":focus-within")) line.current.scrollIntoView({ block: "nearest" });
  }, [expanded]);
  return <>
    <div ref={line} className={["file-node root", hues[row.hue], expanded && "open", row.ticked && "checked"].filter(Boolean).join(" ")}>
      <Tick aria-label={"Select " + row.id} checked={row.ticked} mixed={row.mixed} disabled={!row.selectable}
        onChange={(e) => tick(row.id, e.currentTarget.checked)} />
      <button className="file-label" aria-expanded={expanded} title={row.about + "\n" + row.path} onClick={() => act({ open: { folder: row.id } })}>
        <Icon shape="chevron" className="chevron" /><Icon shape="folder" className="file-icon" />
        <b className="file-id">{row.id}</b><b className="filename">{row.name}</b><small className="file-count">{row.count}</small>
      </button>
      <span className="file-bytes">{row.all}</span><Reveal id={row.id} path={row.path} />
    </div>
    {row.inside?.message && <p className="file-note" role="status">{row.inside.message}</p>}
  </>;
}

function Entry({ file }: { file: File }) {
  const { key, directory, expanded, ticked } = file;
  return <div className={["file-node", hues[file.hue], ticked && "checked"].filter(Boolean).join(" ")}>
    <Tick aria-label={"Select " + key} checked={ticked} mixed={file.mixed} onChange={(e) => tick(key, e.currentTarget.checked)} />
    <button className="file-label" style={{ "--depth": file.depth } as CSSProperties} title={file.path}
      aria-expanded={directory ? expanded : undefined} onClick={() => directory ? act({ open: { folder: key } }) : tick(key, !ticked)}>
      <i className="twig" />
      {directory ? <><Icon shape="chevron" className="chevron" /><Icon shape="folder" className="file-icon" /></> : <Glyph name="file" />}
      <span className="filename">{file.label}</span><small className="file-count">{file.count}</small>
    </button>
    <span className="file-bytes">{file.size}</span><Reveal id={key} path={file.path} />
  </div>;
}

/** Native modal focus containment. Cancel is the only initial action and Escape invalidates the token. */
function Preview({ preview }: { preview: CleanPreview }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const { confirmation } = preview;
  useLayoutEffect(() => {
    const node = dialog.current!;
    node.showModal();
    cancel.current?.focus();
    return () => node.close();
  }, []);
  return <dialog ref={dialog} className="file-review" aria-labelledby="file-question" aria-describedby="file-summary"
    onCancel={(event) => { event.preventDefault(); act("cancel"); }}>
    <h2 id="file-question"><Glyph name="trash" />{preview.action}{confirmation && "?"}</h2>
    <p id="file-summary">{preview.summary}</p>
    <details open>
      <summary>Selected paths</summary>
      <ul tabIndex={0}>
        {preview.files.map((path) => <li key={path}>{path}</li>)}
        {preview.notes.map((line, i) => <li key={i} className="warn">{line}</li>)}
      </ul>
    </details>
    <div className="file-actions">
      <button ref={cancel} onClick={() => act("cancel")}>Cancel</button>
      {confirmation && <button className="danger" onClick={() => act({ delete: { confirmation } })}>{preview.action}</button>}
    </div>
  </dialog>;
}
