import { useMemo, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import type { Detail, Facts, Runs, SolverChart, Tile } from "../shared/contract";
import { act } from "../shared/jobAction";
import { Actions } from "../shared/JobControls";

/** An open job: its runs, and the parameters, facts and log of one of them. */
export function JobDetail({ job, archive, detail: { runs, facts, controls } }: { job: string; archive: boolean; detail: Detail }) {
  const detail = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    detail.current?.querySelector(".tile.picked")?.scrollIntoView({ block: "nearest", inline: "nearest" });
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
      {facts && <RunFacts key={controls.target} job={controls.target ?? job} archive={archive} facts={facts} />}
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
      aria-label={`${run}, ${name}, ${look === "waiting" ? text : look + ", " + text}`}
      onClick={() => act({ pick: { run } })}
    >
      {named && <b>{name}</b>}
      <span>{text}</span>
    </button>
  );
}

function Tabs({ title, labels, selected, pick }: {
  title: string; labels: string[]; selected: string; pick: (label: string) => void;
}) {
  return (
    <div className="detail-tabs" role="group" aria-label={title}>
      {labels.map(label => (
        <button type="button" key={label} aria-pressed={selected === label} onClick={() => pick(label)}>{label}</button>
      ))}
    </div>
  );
}

function SolverPlot({ chart }: { chart: SolverChart }) {
  const [mode, setMode] = useState("Batch time");
  const [cursor, setCursor] = useState<number>();
  const last = chart.points.length - 1;
  const selected = Math.min(last, cursor ?? chart.cursor);
  const counts = mode === "Samples";
  const at = chart.points[selected]!;
  const label = counts ? at.countLabel : at.timeLabel;
  const x = (i: number) => 100 * chart.points[i]!.x;
  const y = (point: SolverChart["points"][number]) => 100 * (1 - (counts ? point.count : point.time));
  const path = useMemo(() => chart.points.map(point =>
    100 * point.x + "," + 100 * (1 - (counts ? point.count : point.time))).join(" "), [chart, counts]);
  return (
    <section>
      <div className="detail-title">
        <h4>Solver</h4>
        <Tabs title="Solver chart" labels={["Batch time", "Samples"]} selected={mode} pick={setMode} />
      </div>
      <div className="solver-plot">
        <div className="solver-axis">{(counts ? chart.counts : chart.times).map(tick => <span key={tick}>{tick}</span>)}</div>
        <div className="solver-line" role="slider" tabIndex={0} aria-valuemin={0} aria-valuemax={last}
          aria-valuenow={selected} aria-valuetext={label} aria-label={mode}
          onPointerMove={event => {
            const box = event.currentTarget.getBoundingClientRect();
            setCursor(Math.round(last * Math.max(0, Math.min(1, (event.clientX - box.left) / box.width))));
          }}
          onKeyDown={event => {
            const keys: Record<string, number> = { ArrowLeft: selected - 1, ArrowRight: selected + 1, Home: 0, End: last };
            const next = keys[event.key];
            if (next === undefined) return;
            event.preventDefault();
            setCursor(Math.min(last, Math.max(0, next)));
          }}>
          <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
            {[0, 25, 50, 75, 100].map(pos => <line key={pos} x1="0" x2="100" y1={pos} y2={pos} />)}
            <polygon points={"0,100 " + path + " 100,100"} />
            <polyline points={path} />
          </svg>
          {chart.points.map((point, i) => point.tick && (
            <span key={i} className="solver-tick" style={{ left: x(i) + "%" }}>{point.tick}</span>
          ))}
          <span className="solver-cursor" style={{ left: x(selected) + "%" }}><i style={{ top: y(at) + "%" }} /></span>
          <span className="solver-tip" style={{ left: "clamp(74px," + x(selected) + "%,100% - 74px)" }}>{label}</span>
        </div>
      </div>
    </section>
  );
}

function RunFacts({ archive, job, facts: { title, params, run, remark, log, events, solver } }: {
  archive: boolean; job: string; facts: Facts;
}) {
  const [activity, setActivity] = useState("Both");
  const fields = <dl>{run.map(({ name, value }) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>;
  return (
    <div className="facts">
      {remark && <p className={remark.tone}>{remark.text}</p>}
      <div className="run-overview">
        {solver ? <SolverPlot chart={solver} /> : <section><h4>Run</h4>{fields}</section>}
        {params.length > 0 && (
          <section>
            <h4>{title}</h4>
            <dl className="values">{params.map(({ name, value }) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
          </section>
        )}
      </div>
      {solver && <details><summary>Run</summary>{fields}</details>}
      {!archive && (
        <>
          <div className="detail-title run-band">
            <h4>Run details <small>{job}</small></h4>
            <Tabs title="Run details" labels={["Both", "History", "Log"]} selected={activity} pick={setActivity} />
          </div>
          <div className="run-activity">
            {activity !== "Log" && (
              <section>
                <h4>Run history</h4>
                <ul>{events.map((line, i) => <li key={i}>{line}</li>)}</ul>
              </section>
            )}
            {activity !== "History" && <SolverLog log={log} />}
          </div>
        </>
      )}
    </div>
  );
}

function SolverLog({ log }: { log: string }) {
  const logBox = useRef<HTMLPreElement>(null);
  const follow = useRef(true);
  useLayoutEffect(() => {
    if (follow.current && logBox.current) logBox.current.scrollTop = logBox.current.scrollHeight;
  }, [log]);
  return (
    <section>
      <div className="detail-title">
        <h4>Solver log</h4>
        <button className="small plain" type="button" onClick={() => act("refreshLog")}>Refresh log</button>
      </div>
      {log ? (
        <pre ref={logBox} tabIndex={0} onScroll={({ currentTarget: box }) => {
          follow.current = box.scrollTop + box.clientHeight >= box.scrollHeight - 2;
        }}>{log}</pre>
      ) : <p className="plain">Nothing yet.</p>}
    </section>
  );
}
