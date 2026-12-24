import { type CSSProperties, useEffect, useState } from "react";
import type { Lane, QueueView, Schedule as View } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { useWidth } from "../shared/useWidth";
import { act } from "./act";
import { ClipButton } from "./Clip";

const percent = (part: number) => `${part * 100}%`;

function position(axis: HTMLButtonElement, clientX: number) {
  const box = axis.getBoundingClientRect();
  return Math.max(0, Math.min(1, (clientX - box.left) / box.width));
}

/** Every computer is a track, every run a clip on it. Width is time, height is the number of cores. */
export function Schedule({ schedule, spans }: Pick<QueueView, "schedule" | "spans">) {
  const { now, showNow, clock, marks, lanes, zoomAt, canZoomIn, canZoomOut } = schedule;
  const [axis, width] = useWidth<HTMLButtonElement>();
  useEffect(() => { if (width) act({ width: { pixels: width } }); }, [width]);

  useEffect(() => {
    const ruler = axis.current;
    if (!ruler) return;
    let pixels = 0;
    let last = 0;
    const wheel = (event: WheelEvent) => {
      if (!event.deltaY || event.ctrlKey || event.metaKey) return;
      event.preventDefault();
      // Trackpads send many small pixel deltas for a single gesture.
      if (event.timeStamp - last > 180 || pixels * event.deltaY < 0) pixels = 0;
      last = event.timeStamp;
      pixels += event.deltaY;
      if (event.deltaMode === WheelEvent.DOM_DELTA_PIXEL && Math.abs(pixels) < 60) return;
      pixels = 0;
      const inward = event.deltaY < 0;
      if (inward ? canZoomIn : canZoomOut) act({ zoom: { at: position(ruler, event.clientX), inward } });
    };
    ruler.addEventListener("wheel", wheel, { passive: false });
    return () => ruler.removeEventListener("wheel", wheel);
  }, [axis, canZoomIn, canZoomOut]);

  const [height, setHeight] = useState(() => window.innerHeight);
  useEffect(() => {
    const resize = () => setHeight(window.innerHeight);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);

  const rows = lanes.reduce((sum, lane) => sum + lane.rows, 0);
  const core = Math.max(4, Math.min(10, height * 0.29 / Math.max(1, rows)));
  return (
    <>
      <div id="history">
        <h2>Run timeline</h2>
        <p id="time-range">{schedule.range}</p>
        <div className="segments" role="group" aria-label="Zoom">
          <button type="button" title="Zoom out" aria-label="Zoom out" disabled={!canZoomOut} onClick={() => act({ zoom: { at: zoomAt, inward: false } })}>−</button>
          <button type="button" title="Zoom in" aria-label="Zoom in" disabled={!canZoomIn} onClick={() => act({ zoom: { at: zoomAt, inward: true } })}>+</button>
        </div>
        <div className="segments" role="group" aria-label="Time shown">
          {spans.map(({ minutes, choice }) => (
            <button key={minutes} type="button" aria-pressed={choice.picked} onClick={() => act({ span: { minutes } })}>{choice.name}</button>
          ))}
        </div>
        <div className="segments" role="group" aria-label="Move along the time axis">
          <button type="button" title="Earlier" aria-label="Earlier" disabled={!schedule.earlier} onClick={() => act({ pan: { forward: false } })}>←</button>
          <button type="button" title="Later" aria-label="Later" disabled={!schedule.later} onClick={() => act({ pan: { forward: true } })}>→</button>
          <button type="button" onClick={() => act("live")}>Live</button>
        </div>
      </div>
      <div id="tracks" role="group" aria-label="Run timeline" style={{ "--core": `${core}px` } as CSSProperties}>
        <button type="button" id="axis" ref={axis} title="Click to focus on a time. Scroll to zoom in or out." aria-label="Zoom in on the time axis"
          onClick={(event) => act({ focus: { at: event.detail ? position(event.currentTarget, event.clientX) : 0.5 } })}>
          {marks.filter((mark) => mark.text).map((mark) => <span key={mark.at} style={{ left: percent(mark.at) }}>{mark.text}</span>)}
          {showNow && <b style={{ left: percent(now) }} title={clock}>Now</b>}
        </button>
        <div id="lanes">
          {lanes.map((lane) => <Track key={lane.id} lane={lane} schedule={schedule} width={width} core={core} />)}
        </div>
        <p id="run-detail" role="status">{schedule.detail}</p>
      </div>
    </>
  );
}

function Track({ lane, schedule, width, core }: { lane: Lane; schedule: View; width: number; core: number }) {
  return (
    <div className="lane">
      <div className="lane-name">
        <h3><Icon shape={lane.system} />{lane.name}</h3>
        <small>{lane.usage}</small>
        {lane.closed && <p className="closed">{lane.closed}</p>}
      </div>
      <div className="slots" style={{ height: lane.rows * core }}>
        {lane.slots.map(({ row, text }) => {
          const last = row === lane.rows - 1;
          // Keep the final label inside the plot, with a full line clear of its neighbour.
          if (!last && (lane.rows - row) * core < 24) return null;
          return <span key={row} style={{ top: last ? Math.max(0, lane.rows * core - 12) : row * core }}>{text}</span>;
        })}
      </div>
      <div className="plot" role="group" aria-label={`Runs on ${lane.name}`} style={{ "--count": lane.rows } as CSSProperties}>
        {schedule.marks.map((mark) => <i key={mark.at} className="tick" style={{ left: percent(mark.at) }} />)}
        {schedule.showNow && <i className="now" style={{ left: percent(schedule.now) }} />}
        {width > 0 && lane.clips.map((clip) => <ClipButton key={clip.key} clip={clip} axis={width} />)}
      </div>
    </div>
  );
}
