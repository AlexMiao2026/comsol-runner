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

  const pressure = {
    normal: ["Normal", "good", 0], hold: ["High", "warn", 1],
    freeze: ["Very high", "warn", 2], stop: ["Critical", "bad", 3],
  };

  function reading(label, sample) {
    if (!sample) return { label, usage: "—", percent: "—", about: label + " · No data", height: 0, tone: "" };
    const { usedMb, totalMb, atMs } = sample;
    const [level, tone] = pressure[sample.pressure];
    const height = usedMb / totalMb;
    const usage = (usedMb / 1024).toFixed(1) + " / " + gb(totalMb / 1024);
    const percent = Math.round(height * 100) + "%";
    const when = day(atMs / 1000) + " " + clock(atMs / 1000);
    const about = [when, usage + " used (" + percent + ")", level + " pressure"].join(" · ");
    return { label, level, tone, usage, percent, about, height };
  }

  const windows = m => /Windows/i.test(m.system);
  function readings(m) {
    const cpu = m.online && liveSample(m.cpuLoad);
    const gpu = m.online && liveSample(m.gpuLoad);
    const ram = reading("RAM", m.online && liveSample(m.ram));
    const disk = m.online && m.diskTotal > 0;
    const load = sample => sample ? Math.round(sample.percent) + "%" : "—";
    return {
      cpu: load(cpu), gpu: load(gpu), ram, disk: disk ? gb(m.disk) : "—",
      diskFree: disk ? Math.round(100 * m.disk / m.diskTotal) + "%" : "—",
      commit: m.online && m.commit ? gb(m.commit.freeMb / 1024) : "—"
    };
  }

  function meter(kind, percent) {
    return panel.el("span", { class: "track " + kind, "aria-hidden": "true" },
      panel.el("i", { style: "width:" + (percent === "—" ? "0%" : percent) }));
  }

  Object.assign(panel, { windows, pressure, reading, readings, meter, plural, gb, listed, clock, day, moment, isActive, isWaiting, machineOf, liveSample, closedText, helperControl });
})();
