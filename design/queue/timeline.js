/* The same time scale projects runs, gaps and memory readings. */
(function () {
  "use strict";

  const { $, timeline: view } = panel;
  const queue = panel.page("queue");
  const clock = new Intl.DateTimeFormat("en-GB", { timeStyle: "medium" });
  const MIN_SECONDS = 0.01;

  const rounded = (t) => Math.round(t * 1000) / 1000;
  function time(t, fine = false) {
    const ms = Math.round(t * 1000);
    return clock.format(ms) + (fine ? "." + String(ms % 1000).padStart(3, "0") : "");
  }

  // Merge busy intervals across every computer before applying any filters.
  function idleTimes(runs, now) {
    const gaps = [];
    let until = runs[0]?.start ?? now;
    for (const { start, end } of runs) {
      if (start > now) break;
      if (start > until) gaps.push({ start: until, end: start, length: rounded(start - until) });
      until = Math.max(until, end);
    }
    if (now > until) gaps.push({ start: until, end: now, length: rounded(now - until) });
    return gaps;
  }

  // Reserve at most one fifth of the fitted display for idle time. Spend the
  // short gaps at their real lengths before sharing the rest equally.
  function fittedCap(gaps, busy, fraction) {
    const lengths = gaps.map((gap) => gap.length).sort((a, b) => a - b);
    let budget = busy / 4;
    for (const [i, length] of lengths.entries()) {
      const share = budget / (lengths.length - i);
      if (length >= share) return Math.min(busy * fraction, share);
      budget -= length;
    }
    return busy * fraction;
  }

  function timeline(runs, now, pixels) {
    const first = Math.min(now, runs[0]?.start ?? now);
    const idle = view.compressIdle ? idleTimes(runs, now) : [];
    const busy = rounded(now - first - idle.reduce((sum, gap) => sum + gap.length, 0));
    const fraction = Math.min(20 / pixels, 0.025);
    // Instantaneous attempts still need a nonzero scale.
    const cap = fittedCap(idle, busy || MIN_SECONDS, fraction);
    const total = busy + idle.reduce((sum, gap) => sum + Math.min(gap.length, cap), 0);
    const fit = !runs.length ? 3600 : idle.length && busy ? total : Math.max(MIN_SECONDS, total);
    const limit = idle.length ? fit : Math.max(fit, view.preset);
    const duration = view.minutes ? Math.min(limit, rounded(view.minutes * 60)) : fit;
    const band = Math.min(cap, duration * fraction);
    const gaps = idle.filter((gap) => gap.length > band);
    let removed = 0;
    for (const [i, gap] of gaps.entries()) {
      gap.offset = rounded(gap.start - first - removed) + i * band;
      removed += gap.length;
    }

    // Use offsets from the first run so fractional bands keep their precision.
    function preceding(key, value) {
      let low = 0, high = gaps.length;
      while (low < high) {
        const mid = (low + high) >>> 1;
        if (gaps[mid][key] <= value) low = mid + 1;
        else high = mid;
      }
      return gaps[low - 1];
    }
    function project(t) {
      const gap = preceding("start", t);
      if (!gap) return rounded(t - first);
      if (t >= gap.end) return gap.offset + band + rounded(t - gap.end);
      return gap.offset + band * rounded(t - gap.start) / gap.length;
    }
    function restore(value) {
      const gap = preceding("offset", value);
      if (!gap) return rounded(first + value);
      const within = value - gap.offset;
      if (value >= gap.offset + band) return rounded(gap.end + (within - band));
      return rounded(gap.start + gap.length * within / band);
    }
    return { project, restore, gaps, duration, fit, limit };
  }

  function range(runs, now) {
    const width = $("axis").getBoundingClientRect().width;
    const { project, restore, gaps, duration, fit, limit } = timeline(runs, now, width);
    const remaining = project(now) - duration;
    const latest = duration === fit ? Math.min(0, remaining) : remaining;
    const earliest = Math.min(0, latest);
    const { focus } = view;
    // Snap the last pixel to Now so a round trip through rounded timestamps restores follow.
    const desired = focus ? project(focus.time) - duration * focus.at : latest;
    const origin = latest - desired <= duration / width ? latest : Math.max(earliest, desired);
    const at = (fraction) => restore(origin + fraction * duration);
    const start = at(0);
    const end = origin === latest ? now : at(1);
    const x = (t) => t >= end ? width : t <= start ? 0 : width * (project(t) - origin) / duration;
    const bands = gaps.filter((gap) => gap.end > start && gap.start < end).map((gap) => ({
      ...gap, left: x(gap.start), right: x(gap.end),
    }));
    const ticks = tickMarks(start, end, x, width, duration, bands, origin < latest);
    return { start, end, x, at, width, fit, duration, limit, ticks, bands, now, later: origin < latest };
  }

  function tickMarks(start, end, x, width, duration, bands, detached) {
    const step = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400, 43200]
      .find((n) => n * width >= duration * (duration < 60 ? 95 : 80)) || Math.ceil(duration / 4);
    const ticks = [];
    const inset = step < 1 ? 45 : 30;
    // Skip whole gaps even when zoomed down to milliseconds.
    for (let i = Math.ceil(start / step); i * step < end; i++) {
      const t = i * step;
      const gap = bands.find((b) => t >= b.start && t < b.end);
      if (gap) {
        i = Math.floor(gap.end / step);
        continue;
      }
      const left = x(t);
      if (left < inset || left > width - inset - (detached ? 160 : 70)) continue;
      if (bands.some((b) => left > b.left - inset && left < b.right + inset)) continue;
      ticks.push({ left, text: time(t, step < 1) });
    }
    if (detached && width >= 160) ticks.push({ left: width - 110, text: time(end, duration < 60), end: true });
    return ticks;
  }

  Object.assign(queue, { rounded, range, time, MIN_SECONDS });
})();
