import type { Storage } from "./contract";
import "./usage.css";

export function Usage({ storage }: { storage: Storage }) {
  return <article className="storage-summary">
    <h3>Storage <span>{storage.total}</span></h3>
    <div className="storage-bar">{storage.parts.map(part =>
      <i key={part.label} className={"hue-" + part.hue} title={part.label + " · " + part.size} style={{ flexGrow: part.fraction }} />)}
    </div>
    <div className="storage-key">{storage.parts.map(part =>
      <span key={part.label} className={"hue-" + part.hue}>{part.label} <b>{part.size}</b></span>)}</div>
  </article>;
}
