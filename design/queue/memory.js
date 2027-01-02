/* Hovering a time column compares the same interval across computers. */
(function () {
  "use strict";

  const { $, el, setText, redraw, gb, day, timeline } = panel;
  const queue = panel.page("queue");
  const COLUMNS = 72;
  const pressure = {
    normal: ["Normal", "good", 0], hold: ["High", "warn", 1],
    freeze: ["Very high", "warn", 2], stop: ["Critical", "bad", 3],
  };
  let picked = null;

  queue.memoryReading = lane => reading("Memory", lane.online && panel.liveSample(lane.ram));

  function reading(label, sample) {
    if (!sample) return { label, usage: "—", percent: "—", about: label + " · No data", height: 0, tone: "" };
    const { usedMb, totalMb, atMs } = sample;
    const [level, tone] = pressure[sample.pressure];
    const height = usedMb / totalMb;
    const usage = (usedMb / 1024).toFixed(1) + " / " + gb(totalMb / 1024);
    const percent = Math.round(height * 100) + "%";
    const when = day(atMs / 1000) + " " + queue.time(atMs / 1000);
    const about = [when, usage + " used (" + percent + ")", level + " pressure"].join(" · ");
    return { label, level, tone, usage, percent, about, height };
  }

  function columns(id, scale) {
    const peaks = Array(COLUMNS).fill(null);
    for (const [atMs, usedMb, totalMb, level] of panel.state.memoryHistory[id] || []) {
      const t = atMs / 1000;
      if (t < scale.start || t > scale.end) continue;
      const index = Math.min(COLUMNS - 1, Math.floor(scale.x(t) / scale.width * COLUMNS));
      const score = pressure[level][2] * 2 + usedMb / totalMb;
      if (!peaks[index] || score > peaks[index].score) peaks[index] = { atMs, usedMb, totalMb, pressure: level, score };
    }
    return peaks.map((peak, i) => reading(queue.time(peak ? peak.atMs / 1000 : scale.at((i + 0.5) / COLUMNS)), peak));
  }

  function hover(index) {
    if (picked === index) return;
    picked = index;
    for (const lane of $("lanes").entries.values()) lane.highlightMemory();
  }

  queue.memoryStrip = function () {
    const label = el("div", { class: "ram-label" });
    const percent = el("b");
    const level = el("strong");
    const status = el("span", null, el("span", null, "Pressure "), level);
    const bars = Array.from({ length: COLUMNS }, (_, i) => el("i", {
      style: "left:" + (100 * i / COLUMNS) + "%;width:" + (100 / COLUMNS) + "%",
      on: { pointerenter: () => hover(i) },
    }, el("span")));
    const history = el("div", { class: "ram-history", on: { pointerleave: () => hover(null) } }, bars);
    const strip = el("div", { class: "ram-strip", role: "img" }, history, percent, status);
    let current, samples, last;
    function highlight() {
      if (strip.hidden) return;
      if (last != null) delete bars[last].dataset.picked;
      last = picked;
      if (picked != null) bars[picked].dataset.picked = "true";
      const sample = picked == null ? current : samples[picked];
      redraw(label, [sample.label, sample.usage], () => [sample.label + " ", el("b", null, sample.usage)]);
      label.title = sample.about;
      strip.setAttribute("aria-label", sample.about);
      setText(percent, sample.percent);
      status.hidden = !timeline.showNext || !sample.level;
      level.className = sample.tone;
      setText(level, sample.level ? "● " + sample.level : "");
    }
    return {
      label, strip, highlight,
      update(lane, scale) {
        label.hidden = strip.hidden = !timeline.showRam;
        if (strip.hidden) { picked = null; return; }
        current = queue.memoryReading(lane);
        samples = columns(lane.id, scale);
        samples.forEach(({ tone, height, about }, i) => {
          const bar = bars[i];
          if (bar.title === about) return;
          bar.className = tone;
          bar.title = about;
          bar.firstElementChild.style.height = height * 100 + "%";
        });
        highlight();
      },
    };
  };
})();
