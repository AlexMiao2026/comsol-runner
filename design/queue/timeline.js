/* Keep each interrupted attempt as a separate run, even after the job restarts. */
(function () {
  "use strict";

  const queue = panel.page("queue");
  queue.collectJobs = () => {
    const { jobs, timeline } = panel.state;
    const all = new Map();
    // Match the simulator's live timestamps to the millisecond precision of saved attempts.
    for (const item of jobs) {
      const job = { ...item };
      all.set(job.id, job);
      if (job.start != null) job.start = Math.round(job.start * 1000) / 1000;
      if (job.endedAt != null) job.endedAt = Math.round(job.endedAt * 1000) / 1000;
    }
    for (const run of timeline.runs) {
      if (!run.source && all.has(run.id)) {
        const { machineName, machineCores, system } = run;
        Object.assign(all.get(run.id), { machineName, machineCores, system });
        continue;
      }
      const id = run.source ? JSON.stringify([run.source, run.id]) : run.id;
      all.set(id, {
        ...run, id, originalId: run.id, label: [run.id, run.source].filter(Boolean).join(" · "), archive: true,
        agent: run.replay ? "Replay" : "COMSOL", file: "", params: [], own: [],
        start: run.startMs === null ? null : run.startMs / 1000, endedAt: run.endMs / 1000,
        error: "", warning: "", why: "", percent: run.state === "done" ? 100 : 0,
      });
    }
    queue.jobs = all;
  };

  queue.matches = (entry) => {
    const { project, state, text } = queue.view;
    if (project && entry.project !== project) return false;
    if (state && !entry.jobs.some((j) => (state === "running" ? panel.isActive(j) : j.state === state))) return false;
    if (!text) return true;
    const words = [entry.id, entry.name, entry.project, entry.agent, ...entry.jobs.flatMap((j) => [j.id, j.file, ...j.params.flat()])].join(" ").toLowerCase();
    return text.split(/\s+/).every((word) => words.includes(word));
  };
})();
