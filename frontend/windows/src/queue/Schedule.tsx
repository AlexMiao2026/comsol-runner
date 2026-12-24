import { type CSSProperties, useEffect, useEffectEvent, useRef, useState } from "react";
import type { Lane, Mark, TimelineOptions, Schedule as View } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { useWidth } from "../shared/useWidth";
import { act } from "../shared/jobAction";
import "./axis.css";
import { ClipButton } from "./Clip";

const percent = (part: number) => `${part * 100}%`;
const historyEnd = (mark: Mark) => mark.at === 1 && !mark.gone;

function position(axis: HTMLButtonElement, clientX: number) {
  const box = axis.getBoundingClientRect();
  return Math.max(0, Math.min(1, (clientX - box.left) / box.width));
}

/** Only the history column has a time scale. Measure it directly for pointer and wheel events. */
export function Schedule({ schedule, options }: { schedule: View; options: TimelineOptions }) {
  const { compressIdle, showNow, clock, marks, lanes, zoomAt, canZoomIn, canZoomOut } = schedule;
  const tracks = useRef<HTMLDivElement>(null);
  const [axis, width] = useWidth<HTMLButtonElement>();
  useEffect(() => { if (width) act({ width: { pixels: width } }); }, [width]);

  const zoom = useEffectEvent((at: number, inward: boolean) => {
    if (inward ? canZoomIn : canZoomOut) act({ zoom: { at, inward } });
  });
  useEffect(() => {
    const graph = tracks.current;
    const ruler = axis.current;
    if (!graph || !ruler) return;
    // Chromium sends a synthetic Ctrl modifier for pinch gestures.
    let controlDown = false;
    const key = (event: KeyboardEvent) => { controlDown = event.ctrlKey; };
    const blur = () => { controlDown = false; };
    let pixels = 0;
    let last = 0;
    const wheel = (event: WheelEvent) => {
      if (!event.deltaY || event.shiftKey || event.altKey || event.metaKey) return;
      const pixelWheel = event.deltaMode === WheelEvent.DOM_DELTA_PIXEL;
      if (event.ctrlKey && (controlDown || !pixelWheel)) return;
      event.preventDefault();
      // Trackpads send many small pixel deltas for a single gesture.
      if (event.timeStamp - last > 180 || pixels * event.deltaY < 0) pixels = 0;
      last = event.timeStamp;
      pixels += event.deltaY;
      if (pixelWheel && Math.abs(pixels) < (event.ctrlKey ? 15 : 60)) return;
      pixels = 0;
      zoom(position(ruler, event.clientX), event.deltaY < 0);
    };
    window.addEventListener("keydown", key);
    window.addEventListener("keyup", key);
    window.addEventListener("blur", blur);
    graph.addEventListener("wheel", wheel, { passive: false });
    return () => {
      window.removeEventListener("keydown", key);
      window.removeEventListener("keyup", key);
      window.removeEventListener("blur", blur);
      graph.removeEventListener("wheel", wheel);
    };
  }, [axis]);

  const [height, setHeight] = useState(() => window.innerHeight);
  useEffect(() => {
    const resize = () => setHeight(window.innerHeight);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);

  const [column, setColumn] = useState<number>();
  const rows = lanes.reduce((sum, lane) => sum + lane.rows, 0);
  const core = Math.min(10, height * 0.21 / Math.max(1, rows));
  return (
    <>
      <div id="history">
        <h2>Run timeline</h2>
        <p id="time-range" title={schedule.range}><span>{schedule.range}</span><span>{schedule.shortRange}</span></p>
        <button id="compress-idle" type="button" aria-pressed={compressIdle}
          title="Shorten idle time to thin bands where no computer was running a job."
          onClick={() => act({ compressIdle: { enabled: !compressIdle } })}>Compress idle</button>
        <div className="segments" role="group" aria-label="Zoom">
          <button type="button" title="Zoom out" aria-label="Zoom out" disabled={!canZoomOut} onClick={() => act({ zoom: { at: zoomAt, inward: false } })}>−</button>
          <button type="button" title="Zoom in" aria-label="Zoom in" disabled={!canZoomIn} onClick={() => act({ zoom: { at: zoomAt, inward: true } })}>+</button>
        </div>
        <div className="segments" role="group" aria-label="Move along the time axis">
          <button type="button" title="Earlier" aria-label="Earlier" disabled={!schedule.earlier} onClick={() => act({ pan: { forward: false } })}>←</button>
          <button type="button" title="Later" aria-label="Later" disabled={!schedule.later} onClick={() => act({ pan: { forward: true } })}>→</button>
          <button id="live-time" type="button" aria-pressed={schedule.live} onClick={() => act("live")}>Live</button>
        </div>
      </div>
      <div id="tracks" data-next={options.showNext} ref={tracks} role="group" aria-label="Run timeline" className={showNow ? "show-now" : ""}
        title="Scroll anywhere on the timeline to zoom. Hold Shift to scroll instead.">
        <div className="scale">
          <button type="button" id="axis" ref={axis} title="Click to focus on a time. Scroll to zoom in or out." aria-label="Zoom in on the time axis"
            onClick={(event) => act({ focus: { at: event.detail ? position(event.currentTarget, event.clientX) : 0.5 } })}>
            {marks.map((mark) => historyEnd(mark)
              ? <span key={mark.at} className="history-end">{mark.text}</span>
              : <span key={mark.at} style={{ left: percent(mark.at) }}>{mark.text}</span>)}
          </button>
          <b>{clock}</b>
          {options.showNext && <span className="next-heading">Next up</span>}
        </div>
        <div id="lanes">
          {lanes.map((lane) => (
            <Track key={lane.id} lane={lane} schedule={schedule} options={options} column={column} hover={setColumn}
              core={Math.max(core, lane.minCore, 28 / lane.rows)} />
          ))}
        </div>
      </div>
    </>
  );
}

function Track({ lane, schedule, core, options, column, hover }: {
  lane: Lane; schedule: View; core: number; options: TimelineOptions;
  column: number | undefined; hover: (column?: number) => void;
}) {
  const { helper } = lane;
  const sample = (column === undefined ? undefined : lane.bars[column]?.reading) ?? lane.ram;
  return (
    <div className="lane" style={{ "--core": `${core}px`, "--count": lane.rows } as CSSProperties}>
      <div className="lane-name">
        <h3><Icon shape={lane.system} />{lane.name}</h3>
        <small>{lane.usage}</small>
        {lane.closed && <p className={`closed ${lane.closedTone}`}>{lane.closed}</p>}
        {helper && (
          <button type="button" className="helper" title={helper.hint} disabled={!helper.enabled}
            aria-label={`${helper.label} on ${lane.name}`}
            onClick={() => act({ helper: { machine: lane.id, connect: helper.connect } })}>{helper.label}</button>
        )}
      </div>
      <div className="slots">
        {lane.slots.map(({ row, text }) => {
          const last = row === lane.rows - 1;
          // Keep the final label inside the plot, with a full line clear of its neighbour.
          if (!last && (lane.rows - row) * core < 24) return null;
          return <span key={row} className={last ? "last" : ""} style={{ "--row": row } as CSSProperties}>{text}</span>;
        })}
      </div>
      <div className="plot" role="group" aria-label={`Runs on ${lane.name}`}>
        <div className="history-grid">
          {schedule.marks.map((mark) => !historyEnd(mark) && <i key={mark.at} className="tick" style={{ left: percent(mark.at) }} />)}
          {schedule.gaps.map((gap) => (
            <div key={gap.left} className="idle-band" title={gap.about} style={{ left: percent(gap.left), width: percent(gap.width) }}>
              <span>{gap.label}</span><span aria-hidden="true">//</span>
            </div>
          ))}
          {!schedule.showNow && <i className="history-break" />}
          {lane.clips.map((clip) => <ClipButton key={clip.key} clip={clip} kind="actual" />)}
        </div>
        <div className="progress-grid">{lane.progress.length === 0 && "—"}</div>
        {options.showNext && <div className="next-grid">{lane.nextUp.length === 0 && "No jobs to show"}</div>}
        {lane.progress.map((clip) => <ClipButton key={clip.key} clip={clip} kind="progress" />)}
        {options.showNext && lane.nextUp.map((clip) => <ClipButton key={clip.key} clip={clip} kind="next" />)}
      </div>
      {options.showRam && <>
        <div className="ram-label" title={sample.about}>{sample.label} <b>{sample.usage}</b></div>
        <div className="ram-strip" aria-label={sample.about} role="img">
          <div className="ram-history" onPointerLeave={() => hover()}>
            {lane.bars.map((bar, index) => (
              <i key={index} className={bar.reading.tone} title={bar.reading.about} data-picked={column === index}
                style={{ left: percent(bar.left), width: percent(bar.width) }} onPointerEnter={() => hover(index)}>
                <span style={{ height: percent(bar.height) }} />
              </i>
            ))}
          </div>
          <b>{sample.percent}</b>
          {options.showNext && sample.pressure && <span>Pressure <strong className={sample.tone}>● {sample.pressure}</strong></span>}
        </div>
      </>}
    </div>
  );
}
