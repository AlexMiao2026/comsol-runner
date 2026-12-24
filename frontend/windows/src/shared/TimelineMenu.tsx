import type { TimelineOptions } from "./contract";
import { send } from "./runner";

export function TimelineMenu({ options }: { options: TimelineOptions }) {
  return (
    <select aria-label="Timeline range" value={options.spans.find(s => s.choice.picked)?.minutes ?? ""}
      onChange={event => send({ queue: { span: { minutes: Number(event.currentTarget.value) } } })}>
      {options.customSpan && <option value="" disabled>{options.customSpan}</option>}
      {options.spans.map(({ minutes, choice }) => <option key={minutes} value={minutes}>{choice.name}</option>)}
    </select>
  );
}
