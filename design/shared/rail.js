/* Sidebar controls and the memory history shared across pages. */
(function () {
  "use strict";
  const { $, el, svg, redraw, keyed, machineIcon, button, show } = panel;
  const fold = $("fold");
  fold.onclick = () => {
    const folded = document.body.classList.toggle("folded");
    fold.setAttribute("aria-expanded", String(!folded));
    fold.title = folded ? "Expand sidebar" : "Collapse sidebar";
    fold.setAttribute("aria-label", fold.title);
    panel.draw();
  };

  function pickComputer({ id }) {
    const node = button("", "side-item", () => show("settings", { machine: id }));
    return { node, update(machine) {
      const status = panel.closedText(machine);
      const type = !machine.online ? "Offline" : machine.address ? "SSH" : "Local";
      node.title = machine.name + " · " + (status || type) + " · Open settings";
      redraw(node, [machine.name, status, type], () => [
        machineIcon(machine), el("span", null, machine.name), el("small", { class: status ? "busy" : "" }, type)
      ]);
    }};
  }
  // Use the recorded timestamps to leave missing samples blank.
  function drawMemory({ machines, memoryHistory, now, recording }) {
    const traces = machines.map(({ id, name, ram, online }) => {
      const live = online && panel.liveSample(ram);
      const samples = memoryHistory[id] || [];
      return { name, samples, value: live ? Math.round(live.usedMb / live.totalMb * 100) + "%" : "—" };
    });
    const stamp = traces.map(t => [t.name, t.value, t.samples.at(-1)?.[0]]);
    redraw($("sparks"), [Math.floor(now / 5), stamp, recording.enabled], () => {
      const chart = svg("svg", { viewBox: "0 0 160 54", preserveAspectRatio: "none", "aria-hidden": "true" });
      const labels = el("span", { class: "spark-labels" });
      for (const [i, { name, samples, value }] of traces.entries()) {
        const tone = "trace trace-" + i % 4;
        labels.append(el("span", { class: tone }, el("span", null, name), el("b", null, value)));
        let last = null, path = "";
        for (const [time, used, total] of samples) {
          const x = 160 * (1 - (now - time / 1000) / 900);
          if (x < 0) continue;
          const gap = last === null || time - last > Math.max(15000, recording.interval * 1500);
          path += (gap ? "M" : "L") + x.toFixed(2) + " " + (52 - used / total * 50).toFixed(2);
          last = time;
        }
        if (path) chart.append(svg("path", { class: tone, d: path, "vector-effect": "non-scaling-stroke" }));
      }
      return [chart.childElementCount ? chart : null, labels];
    });
  }
  panel.drawRail = () => {
    const { state } = panel;
    keyed($("computers"), state.machines, m => m.id, pickComputer);
    drawMemory(state);
  };
})();