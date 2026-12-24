/* Words for numbers, sizes and times, and what more than one page asks about jobs and computers. */
(function () {
  "use strict";

  const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
  const gb = (n) => `${n >= 10 || Number.isInteger(n) ? Math.round(n).toLocaleString("en-US") : n.toFixed(1)} GB`;
  const listed = (parts) => parts.filter(Boolean).join(", ");
  const hours = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
  const date = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
  const clock = (time) => hours.format(time * 1000);
  const day = (time) => date.format(time * 1000);
  /* A time, with the date unless it is today. */
  const moment = (time) => (day(time) === day(panel.state.now) ? clock(time) : `${day(time)}, ${clock(time)}`);

  const isActive = (job) => job.state === "running" || job.state === "stopping";
  const isWaiting = (job) => job.state === "waiting";
  const liveSample = (sample) => sample && Math.abs(panel.state.now - sample.atMs / 1000) < 15 ? sample : null;
  const machineOf = (id) => panel.state.machines.find((m) => m.id === id);

  /* Why a computer gets no new jobs, or an empty text. */
  function closedText(machine) {
    if (machine.helperStopped) return "Helper stopped";
    if (machine.stopping) return "Stopping when idle";
    if (!machine.online) return `No connection since ${moment(machine.lastSeen)}`;
    if (machine.paused) return "Takes no new jobs";
    return machine.disk < machine.diskKeep ? "Too little free disk" : "";
  }

  function helperControl(machine) {
    if (!machine.address) return null;
    const online = !machine.online || machine.stopping === true;
    const text = machine.stopping ? "Cancel stop" : machine.online ? "Stop helper" : "Reconnect";
    const button = panel.button(text, "small helper", () => panel.send({ action: "machine", machine: machine.id, online }));
    button.title = machine.stopping ? "Keep the helper running." : online ? "Reconnect to " + machine.name + "."
      : "Stop taking new jobs and close the helper after running jobs finish.";
    return button;
  }

  Object.assign(panel, { plural, gb, listed, clock, day, moment, isActive, isWaiting, machineOf, liveSample, closedText, helperControl });
})();
