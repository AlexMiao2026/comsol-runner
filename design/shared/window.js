/* The window: its pages, the last state of the engine, the line that says whether it answers, and the
 * note after a command.
 *
 * The window decides nothing itself. Plan, reasons and warnings come from the engine, so the command line
 * shows the same answers. */
(function () {
  "use strict";

  const { $, el, button, setText, clock, isActive, isWaiting } = panel;
  const pages = new Map();
  let shown = "";
  let heardAt = 0;
  let noteTimer = 0;

  // ------------------------------------------------------------------ pages

  /* Add a page. The object that comes back belongs to the files of its folder, which give it `draw()`,
   * called after every change while the page is shown, and `arrive(what)` if another page leads to it. */
  function addPage(id, name, html) {
    const tab = button(name, "", () => show(id));
    tab.id = `to-${id}`;
    document.querySelector("nav").append(tab);
    const section = el("section", { id: `page-${id}`, class: "page", hidden: true, "aria-label": name });
    section.innerHTML = html;
    document.querySelector("main").append(section);
    pages.set(id, { draw() {}, arrive() {} });
    return pages.get(id);
  }

  function show(id, what) {
    if (id !== shown && !what) window.scrollTo(0, 0);
    shown = id;
    draw();
    if (what) pages.get(id).arrive(what);
  }

  function draw() {
    for (const id of pages.keys()) {
      $(`page-${id}`).hidden = id !== shown;
      $(`to-${id}`).setAttribute("aria-current", id === shown ? "page" : "false");
    }
    const running = panel.state.jobs.filter(isActive).length;
    const waiting = panel.state.jobs.filter(isWaiting).length;
    document.title = running || waiting ? `${running} running, ${waiting} waiting` : "COMSOL runner";
    pages.get(shown).draw();
  }

  /* The engine speaks at least every 2 seconds. After 5 silent seconds the window says so. */
  function drawConnection() {
    const lost = performance.now() - heardAt > 5000;
    $("lost").hidden = !lost;
    $("live").classList.toggle("lost", lost);
    setText($("live"), lost ? `Last state of ${clock(panel.state.now)}` : clock(panel.state.now));
  }

  // ------------------------------------------------------------------ commands

  function note(message, undo, bad) {
    clearTimeout(noteTimer);
    $("toast").replaceChildren(...(message ? [el("p", { class: bad ? "bad" : "" }, message, undo ? button("Undo", "small", () => send({ action: "undo", number: undo })) : "")] : []));
    noteTimer = setTimeout(() => $("toast").replaceChildren(), undo ? 12000 : 6000);
  }

  async function send(command) {
    const result = await window.sampleEngine.send(command);
    note(result.message, result.undo, !result.ok);
    draw(); // a field that was refused goes back to the value of the engine
    return result;
  }

  // ------------------------------------------------------------------ start

  function start(first) {
    shown = first;
    $("start-engine").addEventListener("click", () => send({ action: "engine" }));
    addEventListener("resize", draw);
    window.sampleEngine.subscribe((state) => {
      panel.state = state;
      heardAt = performance.now();
      draw();
      drawConnection();
    });
    setInterval(drawConnection, 1000);
  }

  Object.assign(panel, { state: null, addPage, page: (id) => pages.get(id), show, draw, send, start });
})();
