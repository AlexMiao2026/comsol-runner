/* Sidebar controls shared across pages. */
(function () {
  "use strict";
  const { $, el, redraw, keyed, machineIcon, button, show } = panel;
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
  panel.drawRail = () => {
    const { state } = panel;
    keyed($("computers"), state.machines, m => m.id, pickComputer);
  };
})();