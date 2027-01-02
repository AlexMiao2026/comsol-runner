import { type CSSProperties, type ReactNode, useEffect, useEffectEvent, useId, useRef, useState } from "react";
import type { Lane, Mark, TimelineOptions, Schedule as View } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { useWidth } from "../shared/useWidth";
import { act } from "../shared/jobAction";
import { TimelineMenu } from "../shared/TimelineMenu";
import { ClipButton, HistoryClips } from "./Clip";
import { RamHover, RamStrip } from "./RamStrip";
import { useLaneSizes } from "./useLaneSizes";
import "./axis.css";

const percent = (part: number) => `${part * 100}%`;
const historyEnd = (mark: Mark) => mark.at === 1 && !mark.gone;

function position(axis: HTMLButtonElement, clientX: number) {
  const box = axis.getBoundingClientRect();
  return Math.max(0, Math.min(1, (clientX - box.left) / box.width));
}

type Props = { schedule: View; options: TimelineOptions };

export function TimelineControls({ schedule, options }: Props) {
  const { compressIdle, zoomAt, canZoomIn, canZoomOut } = schedule;
  return (
    <div id="history">
      <button id="compress-idle" type="button" aria-pressed={compressIdle}
        title="Shorten idle time to thin bands where no computer was running a job."
        onClick={() => act({ compressIdle: { enabled: !compressIdle } })}><Icon shape="compress" />Compress idle</button>
      <div className="segments" role="group" aria-label="Zoom">
        <button type="button" title="Zoom out" aria-label="Zoom out" disabled={!canZoomOut} onClick={() => act({ zoom: { at: zoomAt, inward: false } })}>−</button>
        <TimelineMenu options={options} />
        <button type="button" title="Zoom in" aria-label="Zoom in" disabled={!canZoomIn} onClick={() => act({ zoom: { at: zoomAt, inward: true } })}>+</button>
      </div>
      <div className="segments" role="group" aria-label="Move along the time axis">
        <button type="button" title="Earlier" aria-label="Earlier" disabled={!schedule.earlier} onClick={() => act({ pan: { forward: false } })}>←</button>
        <button type="button" title="Later" aria-label="Later" disabled={!schedule.later} onClick={() => act({ pan: { forward: true } })}>→</button>
        <button id="live-time" type="button" aria-pressed={schedule.live} onClick={() => act("live")}>Live</button>
      </div>
    </div>
  );
}

/** Only the history column has a time scale. Measure it directly for pointer and wheel events. */
export function Schedule({ schedule, options, hasBulk }: Props & { hasBulk: boolean }) {
  const { showNow, clock, marks, canZoomIn, canZoomOut } = schedule;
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

  return (
    <div id="tracks" data-next={options.showNext} ref={tracks} role="group" aria-label="Run timeline" className={showNow ? "show-now" : ""}
      title="Scroll anywhere on the timeline to zoom. Hold Shift to scroll instead.">
      <div className="scale">
        <span className="computer-heading">Computer</span>
        <button type="button" id="axis" ref={axis} title="Click to focus on a time. Scroll to zoom in or out." aria-label="Zoom in on the time axis"
          onClick={(event) => act({ focus: { at: event.detail ? position(event.currentTarget, event.clientX) : 0.5 } })}>
          {marks.map((mark, index) => historyEnd(mark)
            ? <span key={index} className="history-end">{mark.text}</span>
            : <span key={index} style={{ left: percent(mark.at) }}>{mark.text}</span>)}
        </button>
        <b title={clock}>{clock}</b>
        {options.showNext && <span className="next-heading">Next up</span>}
      </div>
      <Lanes schedule={schedule} options={options} width={width} hasBulk={hasBulk} />
    </div>
  );
}

function Lanes({ schedule, options, width, hasBulk }: Props & { width: number; hasBulk: boolean }) {
  const { ref, heights, divider } = useLaneSizes(schedule.lanes, options.showRam, hasBulk);
  return <RamHover><div id="lanes" ref={ref}>
    {schedule.lanes.map((lane, index) => (
      <Track key={lane.id} lane={lane} schedule={schedule} options={options} width={width} height={heights[index]!}>{divider(index)}</Track>
    ))}
  </div></RamHover>;
}

function Track({ lane, schedule, height, width, options, children }: {
  lane: Lane; schedule: View; height: number; width: number; options: TimelineOptions; children: ReactNode;
}) {
  const core = height / lane.rows;
  return (
    <div className="lane" style={{ "--core": `${core}px`, "--count": lane.rows } as CSSProperties}>
      <ComputerSummary lane={lane} />
      <div className="plot" role="group" aria-label={`Runs on ${lane.name}`}>
        <div className="history-grid">
          {schedule.marks.map((mark, index) => !historyEnd(mark) && <i key={index} className="tick" style={{ left: percent(mark.at) }} />)}
          {schedule.gaps.map((gap, index) => (
            <div key={index} className="idle-band" title={gap.about} style={{ left: percent(gap.left), width: percent(gap.width) }}>
              <span>{gap.label}</span><span aria-hidden="true">//</span>
            </div>
          ))}
          {!schedule.showNow && <i className="history-break" />}
          <HistoryClips clips={lane.clips} width={width} core={core} />
        </div>
        {options.showNext && <div className="next-grid" />}
        {lane.progress.map((clip) => <ClipButton key={clip.key} clip={clip} kind="progress" />)}
        {options.showNext && lane.nextUp.map((clip) => <ClipButton key={clip.key} clip={clip} kind="next" />)}
      </div>
      {options.showRam && <RamStrip lane={lane} showNext={options.showNext} />}
      {children}
    </div>
  );
}

function ComputerSummary({ lane }: { lane: Lane }) {
  const { settings, ram, resources: r } = lane;
  const tip = useId();
  const [dismissed, dismiss] = useState(false);
  const pair = (label: ReactNode, value: ReactNode) => <span className="pair"><span>{label}</span><b>{value}</b></span>;
  const meter = (kind: string, label: ReactNode, value: string, fill: number) =>
    <span className="mini-gauge">{pair(label, value)}
      <span className={`track ${kind}`} aria-hidden="true"><i style={{ width: percent(fill) }} /></span>
    </span>;
  return <>
    <button type="button" className="lane-name mini" disabled={!settings} aria-describedby={tip}
      title="" onClick={() => settings && act({ openSettings: { machine: settings } })}
      onPointerEnter={() => dismiss(false)} onFocus={() => dismiss(false)}
      onKeyDown={event => { if (event.key === "Escape") dismiss(true); }}>
      <span className="mini-head"><Icon shape={lane.system} /><b>{lane.name}</b>
        {r.status && <span className={`signal ${r.status.tone}`}>{r.status.text}</span>}
      </span>
      {r.online ? <>
        {pair("Booked", lane.coreUsage)}
        <span className="processors">
          {meter("cpu", "CPU", r.cpu, r.cpuFill)}
          {r.gpu !== null && meter("gpu", "GPU", r.gpu, r.gpuFill)}
        </span>
        {meter("ram", <>RAM <b>{ram.percent}</b></>, ram.usage, lane.ramFill)}
        {pair("RAM pressure", <span className={ram.tone}>{ram.pressure || "—"}</span>)}
        {pair("Disk free", r.diskFree)}
        {r.commitFree && pair("Commit free", <span className={r.commitFree.tone}>{r.commitFree.text}</span>)}
      </> : <span className={lane.closedTone}>{lane.closed}</span>}
    </button>
    <div className="machine-tip" role="tooltip" id={tip} hidden={dismissed || !r.status}>
      {pair(lane.name, r.version)}<span>{r.hardware}</span>
      {lane.closed && <span className={lane.closedTone}>{lane.closed}</span>}
      {r.online && <>
        <div className="breakdown">
          <span>In use</span><span>Jobs</span><span>Others</span><span>Job limit</span>
          {r.breakdown.map(row => <div key={row.name} style={{ display: "contents" }}>
            <span>{row.name}</span><b>{row.jobs}</b><b>{row.others}</b><b>{row.limit}</b>
          </div>)}
        </div>
        {pair("Disk free", `${r.diskFree} of ${r.diskTotal}`)}
        {r.commitFree && pair("Commit free", `${r.commitFree.text} of ${r.commitTotal}`)}
        <span>{r.recordingSummary}</span>
      </>}
    </div>
  </>;
}
