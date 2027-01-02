import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { QueueCommand, QueueControls, QueueField, StopPrompt } from "./contract";
import { Icon, type Shape } from "./Icon";
import { JobMenu } from "./JobMenu";
import { Priority } from "./Priority";
import { Tick } from "./Tick";
import { act } from "./jobAction";

type Controls = { controls: QueueControls };

type FieldProps = Pick<QueueControls, "target" | "expected"> & { field: QueueField };

export function Field(props: FieldProps) {
  // Keep both the option indices and their runs stable while the native picker is in use.
  const [editing, setEditing] = useState<FieldProps>();
  const { target, field, expected } = editing ?? props;
  const begin = () => setEditing(editing ?? props);
  const end = () => setEditing(undefined);
  const picked = field.options.findIndex((option) => option.picked);
  const current = field.options[picked];
  const select = (
    <select
      className={current?.hue == null ? undefined : `priority priority-${current.hue}`}
      aria-label={`${field.label} for ${target ?? "ticked jobs"}`}
      title={[current?.name, field.hint].filter(Boolean).join("\n")}
      value={picked}
      onFocus={begin}
      onPointerDown={begin}
      onKeyDown={event => event.key === "Escape" || event.key === "Tab" ? end() : begin()}
      onBlur={end}
      onChange={(event) => {
        const value = field.options[event.currentTarget.selectedIndex]?.edit;
        end();
        if (value !== undefined && value !== null) act({ edit: { expected, value } });
      }}
    >
      {field.options.map(({ name, edit, hue }, i) => (
        <option key={i} value={i} disabled={edit === null} className={hue === null ? undefined : `priority priority-${hue}`}>{name}</option>
      ))}
    </select>
  );
  return current?.hue == null ? select : (
    <span className="priority-select"><Priority hue={current.hue} />{select}</span>
  );
}

export type PriorityPopup = {
  target: string;
  field: QueueField;
  expected: string;
  at: { x: number; y: number };
};

/** Use the same choices as the inline field, including its current selection and warning. */
export function PriorityMenu({ field, ...props }: PriorityPopup & { close: () => void }) {
  return <JobMenu {...props} direct={field} />;
}

const icons: Partial<Record<QueueCommand, Shape>> = {
  again: "again", remove: "remove", stop: "stopped",
};

export function Commands({ controls: { target, buttons }, compact }: Controls & { compact?: boolean }) {
  return buttons.map(({ command, danger, label }) => {
    const shape = compact && icons[command];
    return (
      <button
        type="button"
        key={command}
        className={shape ? "act" : danger ? "small danger" : "small"}
        title={label}
        aria-label={target ? `${label} ${target}` : label}
        onClick={() => act({ command: { target, command } })}
      >
        {shape ? <Icon shape={shape} /> : label}
      </button>
    );
  });
}

export function Actions({ controls, children }: Controls & { children: ReactNode }) {
  const { target, fields, keep, expected } = controls;
  return (
    <>
      <div className="fields">
        {fields.map((field) => (
          <label key={field.kind}>{field.label}<Field target={target} expected={expected} field={field} /></label>
        ))}
        {/* Replacing the entire label cancels a press if the runs change before release. */}
        {keep && (
          <label className="check" key={expected}>
            <Tick {...keep} onChange={(event) => act({ edit: { expected, value: { keep: { keep: event.currentTarget.checked } } } })} />
            Keep the solved model
          </label>
        )}
      </div>
      <div className="buttons">
        <Commands controls={controls} />
        {children}
      </div>
    </>
  );
}

export function Stop({ prompt }: { prompt: StopPrompt }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const note = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);
  const stop = (keep: boolean) => act({ confirmStop: { keep, note: note.current?.value ?? "" } });
  return (
    <dialog ref={dialog} aria-labelledby="stop-title" aria-describedby="stop-reason" onCancel={() => act("cancelStop")}>
      <h2 id="stop-title">{prompt.title}</h2>
      <p id="stop-reason">{prompt.text}</p>
      <label>{prompt.label}<input type="text" ref={note} maxLength={200} placeholder="Optional note" /></label>
      <div className="buttons">
        <button type="button" onClick={() => act("cancelStop")}>Cancel</button>
        <button type="button" className="danger" onClick={() => stop(false)}>{prompt.can_keep ? "Stop, keep nothing" : "Stop"}</button>
        {prompt.can_keep && <button type="button" className="danger solid" onClick={() => stop(true)}>Stop, keep the solved steps</button>}
      </div>
    </dialog>
  );
}
