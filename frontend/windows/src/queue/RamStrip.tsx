import { createContext, memo, useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { Lane, RamBar } from "../shared/contract";

type Hover = { column: number | undefined; hover: (column?: number) => void };
const Position = createContext<Hover | null>(null);

// A pointer move updates the readings across all lanes without rendering the job clips again.
export function RamHover({ children }: { children: ReactNode }) {
  const [column, hover] = useState<number>();
  return <Position value={{ column, hover }}>{children}</Position>;
}

export function RamStrip({ lane, showNext }: { lane: Lane; showNext: boolean }) {
  const { column, hover } = useContext(Position)!;
  const history = useRef<HTMLDivElement>(null);
  const picked = column === undefined ? undefined : lane.bars[column]?.reading;
  const sample = picked ?? lane.ram;
  const tooltip = picked?.about;

  // Keep the native tooltip on its original hit target. Only the old and new targets change.
  useLayoutEffect(() => {
    if (column === undefined || tooltip === undefined) return;
    const cell = history.current?.children.item(column);
    if (!cell) return;
    cell.setAttribute("data-picked", "true");
    cell.setAttribute("title", tooltip);
    return () => {
      cell.removeAttribute("title");
      cell.removeAttribute("data-picked");
    };
  }, [column, tooltip]);

  return <>
    <div className="ram-label" title={sample.about}>{sample.label} <b>{sample.usage}</b></div>
    <div className="ram-strip" aria-label={sample.about} role="img">
      <div className="ram-history" ref={history} onPointerLeave={() => hover()}>
        <Columns bars={lane.bars} hover={hover} />
      </div>
      <b>{sample.percent}</b>
      {showNext && sample.pressure && <span>Pressure <strong className={sample.tone}>● {sample.pressure}</strong></span>}
    </div>
  </>;
}

const percent = (part: number) => `${part * 100}%`;

// Empty intervals still occupy the same pointer area as recorded samples.
const Columns = memo(function Columns({ bars, hover }: { bars: RamBar[]; hover: Hover["hover"] }) {
  return bars.map(({ reading, left, width, height }, index) => (
    <i key={index} className={reading.tone} style={{ left: percent(left), width: percent(width) }}
      onPointerEnter={() => hover(index)}>{height > 0 && <span style={{ height: percent(height) }} />}</i>
  ));
}, (a, b) => {
  if (a.hover !== b.hover || a.bars.length !== b.bars.length) return false;
  return a.bars === b.bars || a.bars.every((prev, i) => {
    const curr = b.bars[i]!;
    return prev === curr || (prev.height === curr.height && prev.left === curr.left && prev.width === curr.width &&
      prev.reading.tone === curr.reading.tone);
  });
});
