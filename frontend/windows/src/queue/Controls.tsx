import { useLayoutEffect, useRef, type ReactNode } from "react";
import type { QueueCommand, QueueControls, QueueField, StopPrompt } from "../shared/contract";
import { Icon, type Shape } from "../shared/Icon";
import { Tick } from "../shared/Tick";
import { act } from "./act";

type Controls = { controls: QueueControls };

/** Rows, individual runs and the bulk bar use exactly the options the page supplies. */
export function Field({ target, field }: { target: string | null; field: QueueField }) {
  const picked = field.options.findIndex((option) => option.picked);
  const current = field.options[picked];
  return (
    <select
      className={current?.hue == null ? undefined : `priority hue-${current.hue}`}
      aria-label={`${field.label} for ${target ?? "ticked jobs"}`}
      title={current?.name}
      value={picked}
      onChange={(event) => {
        const value = field.options[event.currentTarget.selectedIndex]?.edit;
        if (value !== undefined && value !== null) act({ edit: { target, value } });
      }}
    >
      {field.options.map(({ name, edit, hue }, i) => (
        <option key={i} value={i} disabled={edit === null} className={hue === null ? undefined : `priority hue-${hue}`}>{name}</option>
      ))}
    </select>
  );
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
  const { target, fields, keep } = controls;
  return (
    <>
      <div className="fields">
        {fields.map((field) => (
          <label key={field.kind}>{field.label}<Field target={target} field={field} /></label>
        ))}
        {keep && (
          <label className="check">
            <Tick {...keep} onChange={(event) => act({ edit: { target, value: { keep: { keep: event.currentTarget.checked } } } })} />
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
        <button type="button" className="danger" onClick={() => stop(false)}>Stop, keep nothing</button>
        <button type="button" className="danger solid" onClick={() => stop(true)}>Stop, keep the solved steps</button>
      </div>
    </dialog>
  );
}
