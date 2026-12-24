import { type CSSProperties, useEffect, useRef } from "react";
import type { Card, Gauge, MachineSetting, NewComputer, SettingsIntent, SettingsView } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { send } from "../shared/runner";
import "./settings.css";

const act = (intent: SettingsIntent) => send({ settings: intent });

/** The page Settings: a card for each computer. */
export function Settings({ view }: { view: SettingsView }) {
  const addButton = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);
  function cancel() {
    restoreFocus.current = true;
    act({ adding: { open: false } });
  }
  useEffect(() => {
    if (!view.add && restoreFocus.current) {
      restoreFocus.current = false;
      addButton.current?.focus();
    }
  }, [view.add]);
  return (
    <section id="page-settings" className="page" aria-label="Settings">
      <div className="cards">
        {view.cards.map((card) => <Computer key={card.id} card={card} />)}
        <section className="card add" aria-label="Another computer">
          {view.add ? <AddComputer form={view.add} cancel={cancel} /> : (
            <button ref={addButton} type="button" id="add-machine" onClick={() => act({ adding: { open: true } })}>
              <Icon shape="add" />Add a computer
            </button>
          )}
        </section>
      </div>
    </section>
  );
}

function Computer({ card }: { card: Card }) {
  const { id: machine, gpu, disk } = card;
  return (
    <section className="card" aria-label={card.name}>
      <header>
        <Icon shape={card.system} />
        <h2>{card.name}</h2>
        <p>{card.about}</p>
      </header>
      <p className={`state ${card.status.tone}`}>{card.status.text}</p>
      <fieldset className="part" disabled={Boolean(card.busy)}>
        <div className="connection">
          <h3>Connection</h3>
          <small role="status">{card.busy}</small>
          <button type="button" className="small" onClick={() => act({ check: { machine } })}>Check</button>
        </div>
        {card.connection.map((item) => <Setting key={item.name} machine={machine} item={item} />)}
      </fieldset>
      <div className="part">
        <h3>COMSOL may use at most <small>drag the white line</small></h3>
        {card.gauges.map((gauge) => <Limit key={gauge.limit} machine={machine} gauge={gauge} />)}
        <div className="setting">
          <h4>GPU</h4>
          <small>{gpu.text}</small>
          {gpu.usable && <Switch label="COMSOL may use the GPU" on={gpu.allowed} set={(allowed) => act({ gpu: { machine, allowed } })} />}
        </div>
        <div className="setting">
          <h4>Disk</h4>
          <small>{disk.text}</small>
          <Keep gb={disk.keep} set={(gb) => act({ keep: { machine, gb } })} />
        </div>
        <div className="disk" aria-hidden="true"><i style={{ width: `${disk.used * 100}%` }} /></div>
      </div>
      <footer>
        <label className="takes"><Switch label="Takes new jobs" on={card.takesJobs} set={(jobs) => act({ takes: { machine, jobs } })} />Takes new jobs</label>
        {card.canRemove && <button type="button" className="small plain" disabled={Boolean(card.busy)}
          onClick={() => act({ remove: { machine } })}>Remove</button>}
      </footer>
    </section>
  );
}

/** A live update must not replace a path that is being typed or send a stale value on blur. */
function Setting({ machine, item: { name, value, field } }: { machine: string; item: MachineSetting }) {
  const input = useRef<HTMLInputElement>(null);
  const original = useRef(value);
  useEffect(() => {
    if (input.current && document.activeElement !== input.current && !input.current.matches(":disabled")) {
      input.current.value = value;
    }
  });
  if (!field) return <p className="local"><b>{name}</b><span>{value}</span></p>;
  return (
    <label className="field">
      <span>{name}</span>
      <input type="text" ref={input} defaultValue={value} title={value} spellCheck={false}
        onFocus={(event) => { original.current = event.currentTarget.value; }}
        onBlur={({ currentTarget: node }) => {
          const text = node.value.trim();
          if (text && text !== original.current && text !== value) act({ edit: { machine, field, value: text } });
          else node.value = value;
        }}
        onKeyDown={({ key, currentTarget: node, nativeEvent }) => {
          if (nativeEvent.isComposing) return;
          if (key === "Escape") node.value = value;
          if (key === "Enter" || key === "Escape") node.blur();
        }}
      />
    </label>
  );
}

function AddComputer({ form: { connecting, help }, cancel }: { form: NewComputer; cancel: () => void }) {
  return (
    <form id="add-form" onKeyDown={(event) => {
      if (event.key !== "Escape" || event.nativeEvent.isComposing || connecting) return;
      event.preventDefault();
      cancel();
    }} onSubmit={(event) => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      act({ add: { name: String(data.get("name")), address: String(data.get("address")) } });
    }}>
      <h2>Add a computer</h2>
      <label className="field">
        <span>Name</span>
        <input type="text" name="name" required autoFocus disabled={connecting} placeholder="Lab PC" />
      </label>
      <label className="field">
        <span>SSH address</span>
        <input type="text" name="address" required disabled={connecting} spellCheck={false} placeholder="lab" />
      </label>
      <p>{help}</p>
      <div className="buttons">
        <button type="button" className="plain" disabled={connecting} onClick={cancel}>Cancel</button>
        <button type="submit" className="solid" disabled={connecting}>{connecting ? "Connecting…" : "Connect"}</button>
      </div>
    </form>
  );
}

/** A bar with a handle: the handle is the limit for COMSOL, the fill is what is in use. */
function Limit({ machine, gauge }: { machine: string; gauge: Gauge }) {
  const { limit, name, text, value, most } = gauge;
  const handle = useRef<HTMLInputElement>(null);
  const held = useRef(false);
  useEffect(() => {
    if (handle.current && !held.current) handle.current.value = String(value);
  });
  useEffect(() => {
    const input = handle.current;
    // React has no event for the moment when the handle is let go.
    const drop = () => {
      held.current = false;
      if (input) act({ limit: { machine, limit, value: chosen(input) } });
    };
    input?.addEventListener("change", drop);
    return () => input?.removeEventListener("change", drop);
  }, [machine, limit]);
  return (
    <div className={most > 40 ? "gauge fine" : "gauge"} style={{ "--total": most, "--limit": value / most, "--used": gauge.ours, "--others": gauge.others } as CSSProperties}>
      <div className="gauge-head">
        <h4>{name}</h4>
        <output>{text}</output>
        <small className="in-use">In use: <i className="key used" />{gauge.oursText} <i className="key others" />{gauge.othersText}</small>
      </div>
      <div className="gauge-body">
        <div className="gauge-bar" aria-hidden="true" />
        <input
          ref={handle}
          type="range"
          min={0}
          max={most}
          defaultValue={value}
          aria-label={`Most ${name.toLowerCase()} for COMSOL`}
          aria-valuetext={text}
          onInput={(event) => {
            held.current = true;
            act({ drag: { machine, limit, value: chosen(event.currentTarget) } });
          }}
        />
      </div>
    </div>
  );
}

/** The handle's way begins at 0, so that it stands at the end of what may be used. The least is 1. */
function chosen(handle: HTMLInputElement) {
  const value = Math.max(1, Number(handle.value));
  handle.value = String(value);
  return value;
}

function Switch({ label, on, set }: { label: string; on: boolean; set: (on: boolean) => void }) {
  return <button type="button" role="switch" className="switch" aria-label={label} aria-checked={on} onClick={() => set(!on)}><i /></button>;
}

/** GB of disk that stay free. It counts when the field is left or with Enter. */
function Keep({ gb, set }: { gb: number; set: (gb: number) => void }) {
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (field.current && document.activeElement !== field.current) field.current.value = String(gb);
  });
  const done = (input: HTMLInputElement) => {
    const wanted = input.valueAsNumber;
    if (input.value && input.validity.valid && Number.isSafeInteger(wanted) && wanted >= 0 && wanted !== gb) set(wanted);
    else input.value = String(gb);
  };
  return (
    <label>
      keep <input ref={field} type="number" min={0} step={1} defaultValue={gb} aria-label="GB of disk to keep free"
        onBlur={(event) => done(event.currentTarget)}
        onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); }} /> GB free
    </label>
  );
}
