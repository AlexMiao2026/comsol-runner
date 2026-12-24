/* Words for numbers, sizes and times, and what more than one page asks about jobs and computers. */
(function () {
  "use strict";

  const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
  const gb = (n) => `${n >= 10 || Number.isInteger(n) ? Math.round(n).toLocaleString("en-US") : n.toFixed(1)} GB`;
  const listed = (parts) => parts.filter(Boolean).join(", ");
  const clock = (time) => new Date(time * 1000).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const day = (time) => new Date(time * 1000).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
  /* A time, with the date unless it is today. */
  const moment = (time) => (day(time) === day(panel.state.now) ? clock(time) : `${day(time)}, ${clock(time)}`);

  const isActive = (job) => job.state === "running" || job.state === "stopping";
  const isWaiting = (job) => job.state === "waiting";
  const machineOf = (id) => panel.state.machines.find((m) => m.id === id);

  /* Why a computer gets no new jobs, or an empty text. */
  function closedText(machine) {
    if (!machine.online) return `No connection since ${moment(machine.lastSeen)}`;
    if (machine.paused) return "Takes no new jobs";
    return machine.disk < machine.diskKeep ? "Too little free disk" : "";
  }

  Object.assign(panel, { plural, gb, listed, clock, day, moment, isActive, isWaiting, machineOf, closedText });
})();
