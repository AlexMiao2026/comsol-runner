import { memo, useState } from "react";
import type { Sidebar, Tab } from "./contract";
import { Icon } from "./Icon";
import { send } from "./runner";
import "./sidebar.css";

const Chart = memo(function Chart({ data }: { data: Sidebar }) {
  return <button className="memory-card" type="button" onClick={() => send({ preferences: { machine: null } })}
    title="Open memory recording settings" aria-label="Memory recording settings">
    <Icon shape="memory" className="compact" />
    <b>Memory use <span>↗</span></b>
    <small>{data.recording}</small>
    <svg viewBox="0 0 90 38" preserveAspectRatio="none" aria-hidden="true">
      {data.computers.map(({id, peaks}, i) => {
        let path = "", pen = "M";
        peaks.forEach((n, x) => {
          if (n === null) { pen = "M"; return; }
          path += pen + x + " " + (37 - n * 0.36);
          pen = "L";
        });
        return <path key={id} className={"trace-" + i % 5} d={path} vectorEffect="non-scaling-stroke" />;
      })}
    </svg>
    {data.computers.map(({ id, name, usage }, i) =>
      <span key={id} className={"trace-" + i % 5}><i />{name}<strong>{usage}</strong></span>)}
  </button>;
});

export const Rail = memo(function Rail({ data, tabs, live, example }: { data: Sidebar; tabs: Tab[]; live: string; example: boolean }) {
  const [folded, fold] = useState(false);
  return <header className={"rail" + (folded ? " folded" : "")}>
    <div className="brand"><svg viewBox="0 0 28 28" aria-hidden="true">
      <path d="M2 9 14 2l12 7-12 7z" fill="#ffc6a9"/><path d="m2 9 12 7v10L2 19z" fill="#d98a70"/>
      <path d="m26 9-12 7v10l12-7z" fill="#fcad8b"/><path d="m1 14 13 7.5L27 14M7.6 5l12.8 7.4v6" stroke="#101011" strokeWidth="2.5" fill="none"/>
    </svg><h1>COMSOL runner</h1>
    <button type="button" title={folded ? "Expand sidebar" : "Collapse sidebar"} aria-expanded={!folded}
      onClick={() => fold(!folded)}><Icon shape="fold" /></button></div>
    <div className="rail-content">
      <small>Workspace</small>
      <nav aria-label="Pages">{tabs.map(({page, choice}) =>
        <button type="button" key={page} aria-label={choice.name} title={choice.name}
          aria-current={choice.picked ? "page" : undefined} onClick={() => {
            if (!choice.picked) window.scrollTo(0,0);
            send({show:{page}});
          }}><Icon shape={page}/><span>{choice.name}</span></button>)}</nav>
      <small>Computers</small>
      {data.computers.map(({ id, name, system, online, connection }) =>
        <button key={id} type="button" className="computer-link" title={name + " · " + connection}
          aria-label={name + " settings"} onClick={() => send({ preferences: { machine:id } })}>
          <Icon shape={system}/><span>{name}</span><small>{connection}</small><i className={online ? "online" : "offline"}/>
        </button>)}
    </div>
    <Chart data={data} />
    <footer>{example ? "Preview · Sample data" : live}</footer>
  </header>;
});
