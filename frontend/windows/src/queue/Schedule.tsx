import { memo, type CSSProperties, type ReactNode, useEffect, useEffectEvent, useRef, useState } from "react";
import type { Lane, Mark, RamBar, TimelineOptions, Schedule as View } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { useWidth } from "../shared/useWidth";
import { act } from "../shared/jobAction";
import { TimelineMenu } from "../shared/TimelineMenu";
import { ClipButton, HistoryClips } from "./Clip";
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
  const { showNow, clock, marks, lanes, canZoomIn, canZoomOut } = schedule;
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

  // A change to the slot layout invalidates a gesture, but a new engine reading does not.
  const layout = JSON.stringify(lanes.map(({ id, rows }) => [id, rows]));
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
      <Lanes key={layout} schedule={schedule} options={options} width={width} hasBulk={hasBulk} />
    </div>
  );
}

function Lanes({ schedule, options, width, hasBulk }: Props & { width: number; hasBulk: boolean }) {
  const [column, setColumn] = useState<number>();
  const { ref, heights, divider } = useLaneSizes(schedule.lanes, options.showRam, hasBulk);
  return <div id="lanes" ref={ref}>
    {schedule.lanes.map((lane, index) => (
      <Track key={lane.id} lane={lane} schedule={schedule} options={options} column={column} hover={setColumn}
        width={width} height={heights[index]!}>{divider(index)}</Track>
    ))}
  </div>;
}

function Track({ lane, schedule, height, width, options, column, hover, children }: {
  lane: Lane; schedule: View; height: number; width: number; options: TimelineOptions; children: ReactNode;
  column: number | undefined; hover: (column?: number) => void;
}) {
  const { settings, resources } = lane;
  const core = height / lane.rows;
  const sample = (column === undefined ? undefined : lane.bars[column]?.reading) ?? lane.ram;
  return (
    <div className="lane" style={{ "--core": `${core}px`, "--count": lane.rows } as CSSProperties}>
      <div className="lane-name">
        <h3 title={lane.closed}>
          <Icon shape={lane.system} /><span>{lane.name}</span>
          {settings && <button type="button" className="offline" title={`Open ${lane.name} settings`}
            aria-label={`Connect ${lane.name} in Settings`}
            onClick={() => act({ openSettings: { machine: settings } })} />}
        </h3>
        {!settings && <>
          <Resource name="CPU" value={resources.cpu} fill={resources.cpuFill} />
          {resources.gpu !== null && <Resource name="GPU" value={resources.gpu} fill={resources.gpuFill} />}
        </>}
      </div>
      <div className="slots">
        {lane.slots.map(({ row, text }) => (row === lane.rows - 1 || (lane.rows - row) * core >= 24) && (
          <span key={row} style={{ "--row": row } as CSSProperties}>{text}</span>
        ))}
      </div>
      <div className="plot" role="group" aria-label={`Runs on ${lane.name}`}>
        <div className="history-grid">
          {schedule.marks.map((mark, index) => !historyEnd(mark) && <i key={index} className="tick" style={{ left: percent(mark.at) }} />)}
          {schedule.gaps.map((gap, index) => (
            <div key={index} className="idle-band" title={gap.about} style={{ left: percent(gap.left), width: percent(gap.width) }}>
              <span>{gap.label}</span><span aria-hidden="true">//</span>
            </div>
          ))}
          {!schedule.showNow && <i className="history-break" />}
          <HistoryClips clips={lane.clips} width={width} height={height} core={core} />
        </div>
        {options.showNext && <div className="next-grid" />}
        {lane.progress.map((clip) => <ClipButton key={clip.key} clip={clip} kind="progress" />)}
        {options.showNext && lane.nextUp.map((clip) => <ClipButton key={clip.key} clip={clip} kind="next" />)}
      </div>
      {options.showRam && <>
        <div className="ram-label" title={sample.about}>{sample.label} <b>{sample.usage}</b></div>
        <div className="ram-strip" aria-label={sample.about} role="img">
          <RamHistory bars={lane.bars} hover={hover} column={column} />
          <b>{sample.percent}</b>
          {options.showNext && sample.pressure && <span>Pressure <strong className={sample.tone}>● {sample.pressure}</strong></span>}
        </div>
      </>}
      {children}
    </div>
  );
}

// Only one tooltip is visible. A tick may move every other label without changing a pixel.
type BarProps = { bars: RamBar[]; column: number | undefined; hover: (column?: number) => void };
const RamHistory = memo(function RamHistory({ bars, column, hover }: BarProps) {
  return <div className="ram-history" onPointerLeave={() => hover()}>
    {bars.map(({ reading, left, width, height }, index) => (
      <i key={index} className={reading.tone} title={column === index ? reading.about : undefined}
        data-picked={column === index} style={{ left: percent(left), width: percent(width) }}
        onPointerEnter={() => hover(index)}><span style={{ height: percent(height) }} /></i>
    ))}
  </div>;
}, (a, b) => a.column === b.column && a.hover === b.hover && a.bars.length === b.bars.length &&
  a.bars.every((prev, i) => {
    const curr = b.bars[i]!;
    return prev === curr || (prev.height === curr.height && prev.left === curr.left && prev.width === curr.width &&
      prev.reading.tone === curr.reading.tone && (i !== b.column || prev.reading.about === curr.reading.about));
  }));

function Resource({ name, value, fill }: { name: string; value: string; fill: number }) {
  return <div className="resource" title={name === "GPU" ? "CUDA GPU utilization" : "System CPU utilization"}>
    {name}<span><i style={{ width: percent(fill) }} /></span><b>{value}</b>
  </div>;
}
