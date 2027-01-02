import { type CSSProperties, type ReactNode, useId, useState } from "react";
import type { Lane, Mark, TimelineOptions, Schedule as View } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { axisKey, useTimelineInput } from "./useTimelineInput";
import { act } from "../shared/jobAction";
import { ClipButton, HistoryClips } from "./Clip";
import { RamHover, RamStrip } from "./RamStrip";
import { useLaneSizes } from "./useLaneSizes";
import "./axis.css";

const percent = (part: number) => `${part * 100}%`;
const historyEnd = (mark: Mark) => mark.at === 1 && !mark.gone;

type Props = { schedule: View; options: TimelineOptions };

export function TimelineControls({ schedule }: Pick<Props, "schedule">) {
  const { compressIdle, live } = schedule;
  return (
    <div id="history">
      <button id="compress-idle" type="button" aria-pressed={compressIdle}
        title="Shorten idle time to thin bands where no computer was running a job."
        onClick={() => act({ compressIdle: { enabled: !compressIdle } })}><Icon shape="compress" />Compress idle</button>
      <button id="live-time" type="button" disabled={live} onClick={() => act("live")}
        title={live ? "Following the latest runs" : "Return to now and follow new runs"}
        aria-label={live ? "Live, following the latest runs" : "Live, return to now"}>Live</button>
    </div>
  );
}

export function Schedule({ schedule, options, hasBulk }: Props & { hasBulk: boolean }) {
  const { showNow, clock, marks } = schedule;
  const { tracks, axis, width } = useTimelineInput();

  return (
    <div id="tracks" data-next={options.showNext} ref={tracks} role="group" aria-label="Run timeline" className={showNow ? "show-now" : ""}
      title="Scroll to zoom. Drag left or right to move through time. Hold Shift to scroll vertically.">
      <div className="scale">
        <span className="computer-heading">Computer</span>
        <div id="axis" ref={axis} tabIndex={0} role="group" aria-label="Time axis"
          title="Drag to move through time. Scroll to zoom. Press End to return to now."
          aria-keyshortcuts="ArrowLeft ArrowRight End + -" onKeyDown={axisKey}>
          {marks.map((mark, index) => historyEnd(mark)
            ? <span key={index} className="history-end">{mark.text}</span>
            : <span key={index} style={{ left: percent(mark.at) }}>{mark.text}</span>)}
        </div>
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
      <ComputerSummary lane={lane} height={height} />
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

function ComputerSummary({ lane, height }: { lane: Lane; height: number }) {
  const { settings, resources: r } = lane;
  const tip = useId();
  const [dismissed, dismiss] = useState(false);
  const pair = (label: ReactNode, value: ReactNode) => <span className="pair"><span>{label}</span><b>{value}</b></span>;
  return <>
    <button type="button" className="lane-name mini" disabled={!settings} aria-describedby={tip}
      title="" onClick={() => settings && act({ openSettings: { machine: settings } })}
      onPointerEnter={() => dismiss(false)} onFocus={() => dismiss(false)}
      onKeyDown={event => { if (event.key === "Escape") dismiss(true); }}>
      <span className="mini-head"><Icon shape={lane.system} /><b>{lane.name}</b>
        {r.status && <span className={`signal ${r.status.tone}`}>{r.status.text}</span>}
      </span>
      {lane.meters.map(m => height >= m.minHeight && (
        <span key={m.kind} className={`mini-gauge ${m.kind}`}>
          {pair(m.label, m.value)}
          <span className="track" aria-hidden="true"><i style={{ width: percent(m.fill) }} /></span>
          <span className="pair reading-note">{m.caption}<span className={m.pressure.tone}>{m.pressure.text}</span></span>
        </span>
      ))}
      {!r.online && lane.closed && <span className={lane.closedTone}>{lane.closed}</span>}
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
        {pair("Booked by jobs", lane.coreUsage)}
        {lane.meters.filter(m => height < m.minHeight).map(m =>
          <span key={m.kind} className="pair">{m.caption}<span className={m.pressure.tone}>{m.pressure.text}</span></span>)}
        {pair("Disk free", `${r.diskFree} of ${r.diskTotal}`)}
        {r.commitFree && pair("Commit free", `${r.commitFree.text} of ${r.commitTotal}`)}
        <span>{r.recordingSummary}</span>
      </>}
    </div>
  </>;
}
