import { type CSSProperties, type ReactNode, useEffect, useRef, useState } from "react";
import type { Card, CodeSettings, Gauge, MachineSetting, NewComputer, SettingsIntent, SettingsView, TimelineOptions } from "../shared/contract";
import { Icon } from "../shared/Icon";
import { send } from "../shared/runner";
import { TimelineMenu } from "../shared/TimelineMenu";
import "./settings.css";

const act = (intent: SettingsIntent) => send({ settings: intent });

type Props = { view: SettingsView; timelineOptions: TimelineOptions };

export function Settings({ view, timelineOptions }: Props) {
  const [section, setSection] = useState(view.focus ? `computer:${view.focus}` : "");
  const preferences: [string, string][] = [["timeline", "Timeline"]];
  if (view.codes) preferences.push(["projectCodes", "Project codes"]);
  const preference = preferences.find(([key]) => key === section);
  const card = view.cards.find(item => section === `computer:${item.id}`)
    ?? (preference ? undefined : view.cards[0]);
  const current = card ? `computer:${card.id}` : preference?.[0] ?? "timeline";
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
      <aside className="settings-nav" aria-label="Settings sections" inert={Boolean(view.add)}>
        <h3>Computers</h3>
        {view.cards.map(item => (
          <button type="button" className="pref-pick" key={item.id} aria-pressed={card === item}
            onClick={() => setSection(`computer:${item.id}`)}>
            <Icon shape={item.system} />
            <span><b>{item.name}</b><small className={item.status.tone}>{item.status.text}</small>
              <small className="record-note">{item.resources.recordingSummary}</small></span>
          </button>
        ))}
        <select aria-label="Settings section" value={current} onChange={e => setSection(e.currentTarget.value)}>
          <optgroup label="Computers">{view.cards.map(item => <option key={item.id} value={`computer:${item.id}`}>{item.name}</option>)}</optgroup>
          <optgroup label="Global">{preferences.map(([key, name]) => <option key={key} value={key}>{name}</option>)}</optgroup>
        </select>
        <button ref={addButton} type="button" id="add-machine" onClick={() => act({ adding: { open: true } })}>
          <Icon shape="add" />Add a computer
        </button>
        <h3>Global</h3>
        {preferences.map(([key, name]) => (
          <button className="pref-pick" key={key} type="button" aria-pressed={current === key} onClick={() => setSection(key)}>
            <span className={`pref-icon ${key}`} aria-hidden="true">
              {key === "projectCodes" && <Icon shape="folder" />}
            </span>{name}<Icon shape="chevron" />
          </button>
        ))}
      </aside>
      <div className="settings-detail" key={view.add ? "adding" : current}>
        {view.add ? <AddComputer form={view.add} cancel={cancel} />
          : card ? <Computer card={card} view={view} />
          : view.codes && current === "projectCodes" ? <ProjectCodes codes={view.codes} />
          : <Timeline timelineOptions={timelineOptions} />}
      </div>
    </section>
  );
}

function ProjectCodes({ codes }: { codes: CodeSettings }) {
  return (
    <section className="card">
      <header><h2>Project codes</h2><p>{codes.projectHelp}</p></header>
      <form className="part" onSubmit={event => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        act({ registerProject: { name: String(data.get("name")), code: String(data.get("code")) } });
      }}>
        <h3>Register a project</h3>
        <label className="field"><span>Project name</span><input type="text" name="name" spellCheck={false} required /></label>
        <label className="field"><span>Code</span><input type="text" name="code" spellCheck={false} required /></label>
        <div className="buttons"><button className="solid" type="submit">Register</button></div>
      </form>
      <div className="part">
        <h3>Registered projects</h3>
        {codes.projects.map(({ name, code }) => (
          <div className="setting" key={code}><b>{code}</b><span>{name}</span></div>
        ))}
      </div>
    </section>
  );
}

function MachineCode({ card, codes }: { card: Card; codes: CodeSettings }) {
  return (
    <form className="part" onSubmit={event => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      act({ machineCode: { machine: card.id, code: String(data.get("code")) } });
    }}>
      <h3>Machine code</h3>
      <small>{codes.machineHelp}</small>
      <label className="field">
        <span>Code</span><input key={card.code} type="text" name="code" defaultValue={card.code ?? ""} spellCheck={false} required />
      </label>
      <div className="buttons"><button className="solid" type="submit">Save</button></div>
    </form>
  );
}

function Preference({ name, hint, children }: { name: string; hint: string; children?: ReactNode }) {
  return <div className="setting"><div><h4>{name}</h4><small>{hint}</small></div>{children}</div>;
}

function Timeline({ timelineOptions }: Pick<Props, "timelineOptions">) {
  const ram = (
    <Preference name="Show RAM bars" hint="Align memory use with the run timeline.">
      <Switch label="Show RAM bars" on={timelineOptions.showRam} set={enabled => send({ queue: { showRam: { enabled } } })} />
    </Preference>
  );
  return (
    <section className="card">
      <header><h2>Timeline</h2><p>View preferences</p></header>
      <div className="part">
        <h3>Display</h3>
        <Preference name="Time range" hint="Choose how much history to show.">
          <TimelineMenu options={timelineOptions} />
        </Preference>
        {ram}
        <Preference name="Show next up" hint="Show eligible jobs for each computer.">
          <Switch label="Show next up" on={timelineOptions.showNext} set={enabled => send({ queue: { showNext: { enabled } } })} />
        </Preference>
        <Preference name="Compress idle" hint="Shorten gaps between runs.">
          <Switch label="Compress idle" on={timelineOptions.compressIdle} set={enabled => send({ queue: { compressIdle: { enabled } } })} />
        </Preference>
      </div>
    </section>
  );
}

function Metric({ name, value, hint }: { name: string; value: string; hint: ReactNode }) {
  return (
    <div className="metric">
      <span>{name}</span><b>{value}</b><small>{hint}</small>
    </div>
  );
}

function Computer({ card, view }: { card: Card; view: SettingsView }) {
  const { id: machine, gpu, disk, helper, ram, resources } = card;
  return (
    <section className="card" id="computer" aria-label={card.name}>
      <header>
        <Icon shape={card.system} />
        <div>
          <div className="identity"><h2>{card.name}</h2><span className={`state ${card.status.tone}`}>{card.status.text}</span></div>
          <p>{card.about}</p>
        </div>
        {helper && (
          <button type="button" className="small" title={helper.hint} disabled={!helper.enabled || Boolean(card.busy)}
            aria-label={`${helper.label} on ${card.name}`}
            onClick={() => act({ helper: { machine, connect: helper.connect } })}>{helper.label}</button>
        )}
      </header>
      <div className="machine-summary">
        <Metric name="CPU used" value={resources.cpu} hint="System CPU use" />
        {resources.gpu !== null &&
          <Metric name="GPU used" value={resources.gpu} hint="CUDA GPU use" />}
        <Metric name="RAM used" value={ram.usage}
          hint={<span title={ram.about} className={ram.tone}>{ram.percent}{ram.pressure && ` · ${ram.pressure} pressure`}</span>} />
        <Metric name="Disk free" value={resources.diskFree} hint={`of ${resources.diskTotal}`} />
      </div>
      <Resources card={card} />
      <div className="part">
        <h3>Scheduling</h3>
        <Preference name="Accept new jobs" hint="Current jobs keep running when paused.">
          <Switch label="Accept new jobs" on={card.takesJobs} set={jobs => act({ takes: { machine, jobs } })} />
        </Preference>
        <Preference name="GPU" hint={gpu.text}>
          {gpu.usable && <Switch label="COMSOL may use the GPU" on={gpu.allowed} set={allowed => act({ gpu: { machine, allowed } })} />}
        </Preference>
        <Preference name="Keep disk space free" hint="Minimum free space before starting a job">
          <Keep gb={disk.keep} set={gb => act({ keep: { machine, gb } })} />
        </Preference>
        {resources.commitFree && <div className="pressure-line">
          <span>Windows Commit</span><b>{resources.commitFree.text} free of {resources.commitTotal}</b>
          <span className={resources.commitFree.tone}>{resources.commitStatus}</span>
        </div>}
      </div>
      <Recording card={card} intervals={view.intervals} />
      <fieldset className="part" disabled={Boolean(card.busy)}>
        <div className="connection">
          <h3>Connection</h3>
          <small role="status">{card.busy}</small>
          <button type="button" className="small" onClick={() => act({ check: { machine } })}>Check</button>
          {card.canRemove && <button type="button" className="small plain" aria-label={`Remove ${card.name}`}
            onClick={() => act({ remove: { machine } })}>Remove</button>}
        </div>
        {card.connection.map(item => <Setting key={item.name} machine={machine} item={item} />)}
      </fieldset>
      {view.codes && <MachineCode card={card} codes={view.codes} />}
    </section>
  );
}

function Resources({ card }: { card: Card }) {
  const { id: machine, ram, coreGauge, coreBands, budgetGauge } = card;
  const [preview, setPreview] = useState<{ limit: Gauge["limit"]; value: number }>();
  const bands = card.bands.map(band => ({
    ...band, position: preview?.limit === band.limit ? preview.value : band.value,
  }));
  return (
    <section className="part limits" style={{
      "--physical": (100 * card.physicalFraction) + "%", "--used": card.bookedFraction,
      "--first": (100 * (coreBands[0]?.cores ?? coreGauge.most) / coreGauge.most) + "%",
    } as CSSProperties}>
      <h3>Resource limits</h3>
      <Limit machine={machine} gauge={coreGauge} kind="cpu"
        detail={<small className="in-use">{coreGauge.usage}</small>}
        cells={coreBands.map((group, index) => Array.from({ length: group.cores }, (_, core) =>
          <span key={index + "-" + core} className={"core type" + index}>
            {Array.from({ length: group.rows }, (_, row) => <i key={row} />)}
          </span>))}>
        <div className="core-labels">{coreBands.map((group, index) =>
          <span key={index} className={"type" + index}>{group.label}</span>)}</div>
      </Limit>
      <Limit machine={machine} gauge={budgetGauge} kind="ram"
        detail={<div className="booking-totals"><strong>{card.booked}</strong><span>{card.remaining}</span></div>}
        marks={bands.map(band => <i key={band.limit} className={"mark " + band.limit} aria-hidden="true"
          style={{ left: (band.position * card.physicalFraction) + "%" }} />)}>
        <div className="zone-labels">
          <span>{card.physicalLabel}</span>
          <span className="virtual-label" title="Extra booking capacity above physical RAM.">{card.virtualLabel}</span>
        </div>
      </Limit>
      <div className="ram-section">
        <h4>Physical RAM protection</h4>
        <span className="ram-now" title={ram.about}><b>{ram.usage}</b>
          <span className={ram.tone}>{ram.percent}{ram.pressure && " · " + ram.pressure}</span>
        </span>
      </div>
      <div className="pressure-fields">
        <span>{card.normal}</span>
        {bands.map(band => <label key={band.limit} className={band.limit}>{band.name} &gt;
          <LimitInput machine={machine} {...band} max={100}
            preview={value => setPreview(value ? { limit: band.limit, value } : undefined)} />%
        </label>)}
      </div>
      <small>{card.pressureHelp}</small>
    </section>
  );
}

function Recording({ card, intervals }: { card: Card; intervals: number[] }) {
  const { id: machine, recording, interval } = card;
  return (
    <section className="part recording">
      <h3>Memory recording</h3>
      <Preference name="Record memory use and pressure" hint={card.recordingHint}>
        <Switch label="Record memory use and pressure" on={recording}
          set={enabled => act({ record: { machine, enabled, interval } })} />
      </Preference>
      <Preference name="Sample interval" hint="Time between saved readings.">
        <div className="intervals" role="group" aria-label="Sampling interval">
          {intervals.map(seconds => (
            <button type="button" key={seconds} aria-pressed={seconds === interval} disabled={!recording}
              onClick={() => act({ record: { machine, enabled: recording, interval: seconds } })}>{seconds} s</button>
          ))}
        </div>
      </Preference>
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

function LimitInput({ machine, limit, name, value, max, preview }: Pick<Gauge, "limit" | "name" | "value"> & { machine: string; max: number; preview?: (value?: number) => void }) {
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (field.current && document.activeElement !== field.current) field.current.value = String(value);
  }, [value]);
  return <input ref={field} type="number" min={1} max={max} step={1} required aria-label={name}
    onInput={({ currentTarget }) => preview?.(currentTarget.validity.valid ? currentTarget.valueAsNumber : undefined)}
    defaultValue={value} onKeyDown={({ key, currentTarget }) => {
      if (key === "Escape") currentTarget.value = String(value);
      if (key === "Enter" || key === "Escape") currentTarget.blur();
    }}
    onBlur={({ currentTarget: input }) => {
      preview?.();
      const next = input.valueAsNumber;
      if (input.validity.valid && next !== value) act({ limit: { machine, limit, value: next } });
      input.value = String(value);
    }} />;
}

function Limit({ machine, gauge, kind, detail, cells, marks, children }: {
  machine: string; gauge: Gauge; kind: "cpu" | "ram"; detail: ReactNode;
  cells?: ReactNode; marks?: ReactNode; children: ReactNode;
}) {
  const { limit, name, text, value, most } = gauge;
  const handle = useRef<HTMLInputElement>(null);
  const held = useRef(false);
  useEffect(() => {
    if (handle.current && !held.current) handle.current.value = String(value);
  });
  useEffect(() => {
    const input = handle.current;
    // Native change commits the drag on release.
    const drop = () => {
      held.current = false;
      if (input) act({ limit: { machine, limit, value: chosen(input) } });
    };
    input?.addEventListener("change", drop);
    return () => input?.removeEventListener("change", drop);
  }, [machine, limit]);
  return (
    <div className={"gauge " + kind + "-budget"} style={{ "--total": most, "--limit": value / most } as CSSProperties}>
      <div className="gauge-head">
        <h4>{name}</h4>
        <LimitInput machine={machine} {...gauge} max={most} />
        <output>{gauge.entrySuffix}</output>
        {detail}
      </div>
      <div className="gauge-body">
        <div className="gauge-bar" aria-hidden="true">{cells}</div>
        {marks}
        <input
          ref={handle}
          type="range"
          min={0}
          max={most}
          defaultValue={value}
          aria-label={name + " slider"}
          aria-valuetext={text}
          onInput={(event) => {
            held.current = true;
            act({ drag: { machine, limit, value: chosen(event.currentTarget) } });
          }}
        />
      </div>
      {children}
    </div>
  );
}

/** Zero aligns the handle with the bar. */
function chosen(handle: HTMLInputElement) {
  const value = Math.max(1, Number(handle.value));
  handle.value = String(value);
  return value;
}

function Switch({ label, on, set }: { label: string; on: boolean; set: (on: boolean) => void }) {
  return <button type="button" role="switch" className="switch" aria-label={label} aria-checked={on} onClick={() => set(!on)}><i /></button>;
}

/** Reserved disk space in GB. Commit on blur or Enter. */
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
