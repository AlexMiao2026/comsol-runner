import { useLayoutEffect, useRef, type CSSProperties } from "react";
import type { Detail, Facts, Runs, Tile } from "../shared/contract";
import { act } from "./act";
import { Actions } from "./Controls";

/** An open job: its runs, and the parameters, facts and log of one of them. */
export function JobDetail({ job, archive, detail: { runs, facts, controls } }: { job: string; archive: boolean; detail: Detail }) {
  const detail = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const row = detail.current?.closest(".row");
    row?.scrollIntoView({ block: "nearest" });
    row?.querySelector(".tile.picked")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [controls.target]);
  return (
    <div className="detail" ref={detail}>
      {runs && <RunTiles runs={runs} />}
      {!archive && (
        <div className="foot">
          <b>{controls.target}</b>
          <Actions controls={controls}>
            <button type="button" className="small" onClick={() => act({ files: { job } })}>Show files</button>
          </Actions>
        </div>
      )}
      {facts && <RunFacts key={controls.target} archive={archive} facts={facts} />}
    </div>
  );
}

/** Two parameters make a table with one of them on each side. */
function RunTiles({ runs: { corner, columns, sides, tiles } }: { runs: Runs }) {
  if (!columns.length) return <div className="runs">{tiles.map((tile) => <RunTile key={tile.run} tile={tile} named />)}</div>;
  return (
    <div className="runs crossed" style={{ "--columns": columns.length } as CSSProperties}>
      <span className="corner">{corner}</span>
      {columns.map((name) => <span key={`col-${name}`} className="head">{name}</span>)}
      {sides.flatMap((side, i) => [
        <span key={`side-${side}`} className="side">{side}</span>,
        ...tiles.slice(i * columns.length, (i + 1) * columns.length).map((tile) => <RunTile key={tile.run} tile={tile} />),
      ])}
    </div>
  );
}

function RunTile({ tile, named = false }: { tile: Tile; named?: boolean }) {
  const { run, name, text, look, percent, warned, picked } = tile;
  const classes = ["tile", look, warned && "warned", picked && "picked"];
  return (
    <button
      type="button"
      className={classes.filter(Boolean).join(" ")}
      style={{ "--share": `${look === "running" ? percent : 0}%` } as CSSProperties}
      aria-pressed={picked}
      data-run={run}
      aria-label={`${run}, ${name}, ${look}, ${text}`}
      onClick={() => act({ pick: { run } })}
    >
      {named && <b>{name}</b>}
      <span>{text}</span>
    </button>
  );
}

function RunFacts({ archive, facts: { title, params, run, remark, log, events } }: { archive: boolean; facts: Facts }) {
  const logBox = useRef<HTMLPreElement>(null);
  const follow = useRef(true);
  useLayoutEffect(() => {
    if (follow.current && logBox.current) logBox.current.scrollTop = logBox.current.scrollHeight;
  }, [log]);
  return (
    <div className="facts">
      <section>
        <h4>{title}</h4>
        <dl className="values">{params.flatMap(({ name, value }) => [<dt key={name}>{name}</dt>, <dd key={`${name} value`}>{value}</dd>])}</dl>
      </section>
      <section>
        <h4>Run</h4>
        <dl>{run.flatMap(({ name, value }) => [<dt key={name}>{name}</dt>, <dd key={`${name} value`}>{value}</dd>])}</dl>
        {remark && <p className={remark.tone}>{remark.text}</p>}
      </section>
      {!archive && (
        <section>
          <div className="log-title">
            <h4>Log</h4>
            <button className="small plain" type="button" onClick={() => act("refreshLog")}>Refresh log</button>
          </div>
          {log ? (
            <pre ref={logBox} tabIndex={0} onScroll={({ currentTarget: box }) => {
              follow.current = box.scrollTop + box.clientHeight >= box.scrollHeight - 2;
            }}>{log}</pre>
          ) : <p className="plain">Nothing yet.</p>}
          {events.length > 0 && (
            <details>
              <summary>Run history</summary>
              <ul>{events.map((line, i) => <li key={i}>{line}</li>)}</ul>
            </details>
          )}
        </section>
      )}
    </div>
  );
}
