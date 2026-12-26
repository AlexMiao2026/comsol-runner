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

  // The toolbar and Settings edit the same time scale.
  const query = new URLSearchParams(location.hash.slice(1));
  const timeline = {
    minutes: query.get("scene") === "cutoff" ? 5 : 15,
    compressIdle: query.get("compact") === "1",
    showNext: true, showRam: true, focus: null,
  };
  timeline.preset = timeline.minutes * 60;

  function timelineOptions() {
    const spans = [[15, "15 min"], [60, "1 hour"], [240, "4 hours"], [1440, "24 hours"]]
      .map(([minutes, name]) => ({ minutes, choice: { name, picked: timeline.minutes === minutes } }));
    const { minutes, showRam, showNext, compressIdle } = timeline;
    const seconds = minutes * 60;
    const custom = !minutes ? "All history" : seconds < 1 ? Math.round(seconds * 1000) + " ms"
      : seconds < 60 ? Number(seconds.toFixed(2)) + " s" : Number(minutes.toFixed(1)) + " min";
    return { spans, showRam, showNext, compressIdle, customSpan: spans.some((s) => s.choice.picked) ? "" : custom };
  }

  function changeTimeline(options) {
    Object.assign(timeline, options);
    if ("minutes" in options) {
      timeline.focus = null;
      timeline.preset = timeline.minutes * 60;
    }
    draw();
  }

  $("memory-settings").addEventListener("click", () => show("settings", { section: "recording" }));

  Object.assign(panel, { timeline, timelineOptions, changeTimeline });

  // ------------------------------------------------------------------ pages

  /* Add a page. The object that comes back belongs to the files of its folder, which give it `draw()`,
   * called after every change while the page is shown, and `arrive(what)` if another page leads to it. */
  function addPage(id, name, html) {
    const tab = button([panel.icon("to" + id), el("span", null, name)], "", () => show(id));
    tab.setAttribute("aria-label", name);
    tab.title = name;
    tab.id = `to-${id}`;
    document.querySelector("nav").append(tab);
    const section = el("section", { id: `page-${id}`, class: "page", hidden: true, "aria-label": name });
    section.innerHTML = html;
    if (id !== "queue") {
      section.prepend(el("div", { class: "mast" }, el("h2", null, name)));
    }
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
    const running = [...panel.jobs.values()].filter((job) => isActive(job) && !job.lastSeen).length;
    const waiting = panel.state.jobs.filter(isWaiting).length;
    document.title = "COMSOL runner · Sample data · " + running + " running, " + waiting + " waiting";
    const { enabled, interval } = panel.state.recording;
    setText($("recording-summary"), enabled ? "Last 15 min · Every " + interval + " s" : "Recording paused");
    $("history").hidden = shown !== "queue";
    if (shown === "queue") {
      const { customSpan, spans } = timelineOptions();
      panel.redraw($("zoom"), [customSpan, spans], () => [
        customSpan && el("option", { disabled: true, selected: true, value: "" }, customSpan),
        ...spans.map(({ minutes, choice }) => new Option(choice.name, String(minutes), false, choice.picked)),
      ]);
    }
    pages.get(shown).draw();
    panel.drawRail();
  }

  /* The engine speaks at least every 2 seconds. After 5 silent seconds the window says so. */
  function drawConnection() {
    const lost = performance.now() - heardAt > 5000;
    $("lost").hidden = !lost;
    $("live").classList.toggle("lost", lost);
    setText($("live"), lost ? `Last state of ${clock(panel.state.now)}` : panel.state.paused ? "Queue paused" : "Preview");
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
    const target = query.get("page");
    shown = pages.has(target) ? target : first;
    $("zoom").addEventListener("change", () => changeTimeline({ minutes: Number($("zoom").value) }));
    $("start-engine").addEventListener("click", () => send({ action: "engine" }));
    addEventListener("resize", draw);
    window.sampleEngine.subscribe((state) => {
      panel.state = state;
      panel.collectJobs();
      heardAt = performance.now();
      draw();
      drawConnection();
    });
    setInterval(drawConnection, 1000);
  }

  Object.assign(panel, { state: null, addPage, page: (id) => pages.get(id), show, draw, send, start });
})();
