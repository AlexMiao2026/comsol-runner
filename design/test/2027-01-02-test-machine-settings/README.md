# Computer summaries and settings

Started 2027-01-02. Candidate for review against [Queen](../../app.html) and
[Settings](../../app.html#page=settings) at `2aa0d7c` with the working tree's per-computer
RAM controls. The pressure fields appear when the computer card supplies them.

Open [Queen](app.html) or [Settings](app.html#page=settings) directly.
In [A/B](../../index.html), enter `test/2027-01-02-test-machine-settings/app.html` for B.
The local frame reuses the app's page layouts, controllers and simulated queue.
`preview.js` supplies the new interactions and sample histories. `preview.css` styles them.

Can the timeline show the important readings at the existing column width?
Compare booked cores with the job limit, then compare CPU, GPU, RAM, pressure and free space.
Hover or focus a computer for hardware, job usage, other usage and limits. Click to open its settings.
Try the [offline scene](app.html#scene=offline) to check a lost connection.

Can two computers use different recording intervals without changing the shared timeline?

- Under Computers, switch between Windows and Mac. Memory stays selected. The Windows example
  includes a sample Commit reading of 19 GB free out of 77 GB. Mac omits it.
- Set one interval to 2 seconds or pause its history. Check that the other computer keeps its
  interval. Live readings and pressure controls remain available while history is paused.
- Resources keeps job limits and scheduling. Connection includes the machine code.
  Global holds Timeline and Project codes. Turn on RAM bars in Timeline to inspect both histories.

These are simulated changes for the current preview session. Reload to reset them.
The experiment does not change native settings, collect system data or start jobs.
