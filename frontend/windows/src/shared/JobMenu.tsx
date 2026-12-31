import { useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { QueueField, QueueFieldKind } from "./contract";
import { act } from "./jobAction";
import { Priority } from "./Priority";

type Props = {
  target: string;
  expected: string;
  at: { x: number; y: number };
  close: () => void;
} & ({ direct: QueueField } | { fields: QueueField[]; inspect: () => void });

/** The grip opens Priority directly. Context menus start with the job and its editable fields. */
export function JobMenu(props: Props) {
  const { at, target, expected, close } = props;
  const menu = useRef<HTMLDivElement>(null);
  const [kind, setKind] = useState<QueueFieldKind>();
  const previous = useRef<QueueFieldKind>(undefined);
  const field = "direct" in props ? props.direct : props.fields.find(item => item.kind === kind);

  useLayoutEffect(() => {
    const node = menu.current!;
    function place() {
      const { width, height } = node.getBoundingClientRect();
      const left = at.x + width + 20 <= innerWidth ? at.x + 12 : at.x - width - 12;
      node.style.left = `${Math.max(8, Math.min(innerWidth - width - 8, left))}px`;
      node.style.top = `${Math.max(8, Math.min(innerHeight - height - 8, at.y + 10))}px`;
    }
    node.showPopover();
    place();
    const observer = new ResizeObserver(place);
    observer.observe(node);
    window.addEventListener("resize", place);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", place);
      node.hidePopover();
    };
  }, [at]);

  // Move focus only when entering or leaving a submenu, never on a state refresh.
  useLayoutEffect(() => {
    const node = menu.current!;
    const selector = field ? '[aria-checked="true"]' : `[data-field="${previous.current}"]`;
    const picked = node.querySelector<HTMLButtonElement>(selector);
    (picked ?? node.querySelector<HTMLButtonElement>('[role="menuitemradio"]') ?? node.querySelector("button"))?.focus();
    previous.current = field?.kind;
  }, [at, field?.kind]);

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    event.stopPropagation();
    const node = event.currentTarget;
    const item = event.target as HTMLButtonElement;
    const key = event.key;
    if (key === "Tab") node.hidePopover();
    else if (key === "ArrowRight" && item.hasAttribute("aria-haspopup")) item.click();
    else if (key === "ArrowLeft" && "fields" in props && field) setKind(undefined);
    else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(key)) {
      const items = Array.from(node.querySelectorAll("button"));
      const step = key === "ArrowUp" ? -1 : 1;
      const next = (items.indexOf(item) + step + items.length) % items.length;
      items[key === "Home" ? 0 : key === "End" ? items.length - 1 : next]?.focus();
    } else return;
    event.preventDefault();
  }

  // Keep wheel events over a long menu out of the timeline's zoom handler.
  return createPortal(
    <div ref={menu} className="priority-menu" id={"fields" in props ? "job-menu" : undefined}
      role="menu" popover="auto" aria-label={field ? `Set ${field.label.toLowerCase()} for ${target}` : `Job actions for ${target}`}
      onToggle={event => { if (!event.currentTarget.matches(":popover-open")) close(); }}
      onContextMenu={event => { event.preventDefault(); event.stopPropagation(); }}
      onKeyDown={navigate}>
      {field ? <>
        {"direct" in props ? <b>{target} · {field.label}</b> :
          <button type="button" role="menuitem" tabIndex={-1} onClick={() => setKind(undefined)}>‹ {field.label}</button>}
        {field.options.map(({ name, picked, edit, hue }) => edit !== null && (
          <button type="button" role="menuitemradio" aria-checked={picked} key={name} tabIndex={-1}
            onClick={() => {
              menu.current?.hidePopover();
              if (!picked) act({ edit: { expected, value: edit } });
            }}>
            {hue === null ? name :
              <span className={`priority-label priority-${hue}`}><Priority hue={hue} />{"direct" in props && "Set to "}{name}</span>}
          </button>
        ))}
        {field.hint && <small>{field.hint}</small>}
      </> : "fields" in props && <>
        <b>{target}</b>
        <button type="button" role="menuitem" tabIndex={-1} onClick={() => {
          menu.current?.hidePopover();
          props.inspect();
        }}>Open in Jobs <span aria-hidden="true">↗</span></button>
        {props.fields.map(item => (
          <button type="button" key={item.kind} role="menuitem" aria-haspopup="menu" data-field={item.kind}
            tabIndex={-1} onClick={() => setKind(item.kind)}>
            {item.label}<span>{item.options.find(option => option.picked)?.name}</span><i aria-hidden="true">›</i>
          </button>
        ))}
      </>}
    </div>, document.body);
}
