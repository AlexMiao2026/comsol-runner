/* Settings: one card for each computer, with how it is reached and the most that COMSOL may use of it.
 * Every bar shows the limit and what is in use now. A change counts at once and can be undone. */
(function () {
  "use strict";

  const { $, el, machineIcon, button, setText, redraw, keyed, closedText, plural, gb, listed, send } = panel;

  const page = panel.addPage("settings", "Settings", `
    <div class="cards">
      <div id="machines"></div>
      <section class="card add" aria-label="Another computer">
        <button type="button" id="add-machine"><svg class="icon" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 2.5v11M2.5 8h11"/></svg>Add a computer</button>
        <form id="add-form" hidden>
          <h2>Add a computer</h2>
          <label class="field"><span>Name</span><input type="text" id="new-name" required maxlength="24" placeholder="Lab PC"></label>
          <label class="field"><span>SSH address</span><input type="text" id="new-address" required spellcheck="false" placeholder="lab, or user@192.168.1.20"></label>
          <p>The same address as in a terminal: <code>ssh lab</code>. The runner puts its part there, reads cores, memory and GPU, and looks for COMSOL.</p>
          <div class="buttons">
            <button type="button" class="plain" id="add-cancel">Cancel</button>
            <button type="submit" class="solid" id="add-connect">Connect</button>
          </div>
        </form>
      </section>
    </div>`);

  // ------------------------------------------------------------------ parts of a card

  /* A bar with a handle: the handle is the limit for COMSOL, the fill is what is in use. */
  function gauge(name, unit, save) {
    const value = el("output");
    const use = el("small", { class: "in-use" });
    const bar = el("div", { class: "gauge-bar", "aria-hidden": "true" });
    /* It begins at 0, so that the handle stands at the end of what may be used. The least is 1. */
    const range = el("input", { type: "range", min: 0, step: 1 });
    const chosen = () => (range.value = Math.max(1, range.value));
    let busy = false;
    let last = null;
    const node = el("div", { class: "gauge" }, el("div", { class: "gauge-head" }, el("h4", null, name), value, use), el("div", { class: "gauge-body" }, bar, range));
    const show = (limit) => {
      const { total } = last;
      node.style.setProperty("--limit", limit / total);
      setText(value, `${limit} of ${total}${unit ? ` ${unit}` : ""}`);
      range.setAttribute("aria-valuetext", `${limit} of ${total} ${unit || name.toLowerCase()}`);
    };
    range.addEventListener("input", () => { busy = true; show(chosen()); });
    range.addEventListener("change", async () => { await save(chosen()); busy = false; panel.draw(); });
    return {
      node,
      update({ total, limit, used, others }) {
        last = { total };
        range.max = total;
        range.setAttribute("aria-label", `Most ${name.toLowerCase()} for COMSOL`);
        node.style.setProperty("--total", total);
        node.style.setProperty("--used", Math.min(1, used / total));
        node.style.setProperty("--others", Math.min(1, others / total));
        node.classList.toggle("fine", total > 40);
        redraw(use, [Math.round(used), Math.round(others)], () => ["In use:", el("i", { class: "key used" }), `COMSOL ${Math.round(used)}`, el("i", { class: "key others" }), `others ${Math.round(others)}`]);
        if (busy) return;
        if (Number(range.value) !== limit) range.value = limit;
        show(limit);
      },
    };
  }

  function toggle(label, save) {
    const node = el("button", { type: "button", role: "switch", class: "switch", "aria-label": label, on: { click: () => save(node.getAttribute("aria-checked") !== "true") } }, el("i"));
    return { node, update: (on) => node.setAttribute("aria-checked", String(on)) };
  }

  /* A text field that is sent when the owner leaves it or presses Enter. */
  function field(label, save, hint) {
    const input = el("input", { type: "text", spellcheck: false, "aria-label": label, placeholder: hint || "" });
    let known = "";
    input.addEventListener("change", () => { if (input.value.trim() && input.value.trim() !== known) save(input.value.trim()); else input.value = known; });
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") input.blur(); });
    return { node: el("label", { class: "field" }, el("span", null, label), input), update(text) { known = text; if (document.activeElement !== input && input.value !== text) input.value = text; } };
  }

  // ------------------------------------------------------------------ one computer

  function makeCard({ id }) {
    const set = (settings) => send(Object.assign({ action: "machine", machine: id }, settings));
    const head = el("header");
    const state = el("p", { class: "state" });
    const local = el("p", { class: "local" }, el("b", null, "This computer"), el("span", null, "The runner works here and keeps the files of all jobs here."));
    const address = field("SSH address", (text) => set({ address: text }));
    const check = button("Check", "small", async () => {
      check.disabled = true;
      setText(check, "Checking…");
      await send({ action: "check", machine: id });
      check.disabled = false;
      setText(check, "Check");
    });
    const reach = el("div", { class: "reach" }, address.node, check);
    const comsol = field("COMSOL folder", (text) => set({ comsol: text }));
    const folder = field("Job folder", (text) => set({ folder: text }));
    const cores = gauge("Cores", "", (coreLimit) => set({ coreLimit }));
    const memory = gauge("Memory", "GB", (memoryLimit) => set({ memoryLimit }));
    const gpu = toggle("COMSOL may use the GPU", (gpuAllowed) => set({ gpuAllowed }));
    const gpuText = el("small");
    const gpuLine = el("div", { class: "setting" }, el("h4", null, "GPU"), gpuText, gpu.node);
    const disk = el("i");
    const diskText = el("small");
    const keep = el("input", { type: "number", min: 1, step: 1, "aria-label": "GB of disk to keep free" });
    keep.addEventListener("change", () => { keep.blur(); if (Number(keep.value) > 0) set({ diskKeep: Number(keep.value) }); else panel.draw(); });
    const diskLine = el("div", { class: "setting" }, el("h4", null, "Disk"), diskText, el("label", null, "keep ", keep, " GB free"));
    const takes = toggle("Takes new jobs", (on) => set({ paused: !on }));
    const remove = button("Remove", "small plain", () => send({ action: "remove", machine: id }));

    return {
      node: el("section", { class: "card", "data-machine": id }, head, state,
        el("div", { class: "part" }, el("h3", null, "Connection"), local, reach, comsol.node, folder.node),
        el("div", { class: "part" }, el("h3", null, "COMSOL may use at most ", el("small", null, "drag the white line")), cores.node, memory.node, gpuLine, diskLine, el("div", { class: "disk", "aria-hidden": "true" }, disk)),
        el("footer", null, el("label", { class: "takes" }, takes.node, "Takes new jobs"), remove)),
      update(m) {
        redraw(head, [m.name, m.chip, m.cores, m.memory, m.gpu, m.system], () => [machineIcon(m), el("h2", null, m.name), el("p", null, listed([m.chip, plural(m.cores, "core"), gb(m.memory), m.gpu ? m.gpu.name : "", m.system]))]);
        const closed = closedText(m);
        state.className = `state ${!m.online ? "bad" : closed ? "warn" : "ok"}`;
        setText(state, `${closed || (m.address ? "Connected" : "Ready")}${m.online ? `, COMSOL ${m.version}` : ""}`);
        local.hidden = Boolean(m.address);
        reach.hidden = !m.address;
        remove.hidden = !m.address;
        if (m.address) address.update(m.address);
        comsol.update(m.comsol);
        folder.update(m.folder);
        cores.update({ total: m.cores, limit: m.coreLimit, used: m.use.cores, others: m.others.cores });
        memory.update({ total: m.memory, limit: m.memoryLimit, used: m.use.memory, others: m.others.memory });
        gpu.node.hidden = !m.gpu;
        gpu.update(m.gpuAllowed);
        setText(gpuText, m.gpu ? `${m.gpu.name}, ${m.gpu.memory} GB, one job at a time${m.gpuInUse ? ", in use" : ""}` : "None that COMSOL can use");
        disk.style.width = `${(1 - m.disk / m.diskTotal) * 100}%`;
        setText(diskText, `${gb(m.disk)} of ${gb(m.diskTotal)} free`);
        if (document.activeElement !== keep && Number(keep.value) !== m.diskKeep) keep.value = m.diskKeep;
        takes.update(!m.paused);
      },
    };
  }

  // ------------------------------------------------------------------ another computer

  const form = $("add-form");

  function showForm(open) {
    form.hidden = !open;
    $("add-machine").hidden = open;
    if (open) $("new-name").focus();
    else form.reset();
  }

  $("add-machine").addEventListener("click", () => showForm(true));
  const cancel = $("add-cancel");
  cancel.addEventListener("click", () => {
    showForm(false);
    $("add-machine").focus();
  });
  form.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || event.isComposing || cancel.disabled) return;
    event.preventDefault();
    cancel.click();
  });
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const go = $("add-connect");
    cancel.disabled = go.disabled = true;
    setText(go, "Connecting…");
    const result = await send({ action: "connect", name: $("new-name").value.trim(), address: $("new-address").value.trim() });
    cancel.disabled = go.disabled = false;
    setText(go, "Connect");
    if (result.ok) showForm(false);
  });

  page.draw = () => keyed($("machines"), panel.state.machines, (m) => m.id, makeCard);
})();
