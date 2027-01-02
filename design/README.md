# COMSOL runner design

Open [the app](app.html) to try the sample queue or [the audit](index.html) to review its layout.
Both work from disk without a server, COMSOL or a connection to the real engine.

Try `FN8` in Queen or Jobs to see numbered work alongside the older J IDs. In the
[forecast scene](app.html#scene=forecast), search for `FN8.1.10` to compare two computers.
The label shows the computer only after launch. Hover for the J ID used by actions and files.
Settings lets you register a project code and change the suffix for future runs.
In the [Python scene](app.html#scene=python), search Queen or Jobs for `Python` or `COMSOL`.
Inspect a fit to see its environment, parameters and log. Open the completed fit's files to see its output.

```text
index.html   viewport, theme, layout checks and A/B
  -> app.html    sidebar, commands, selections and one simulated queue
       -> queue/queue.html      Queen
       -> jobs/jobs.html        Jobs
       -> projects/projects.html
       -> files/files.html
       -> settings/settings.html
```

## Current pages

Each folder contains one current HTML layout. Open a page directly to start the app on that page.
Edit it in place. Use Git for earlier versions and [test/](test/README.md) for active experiments.
The app loads only the five pages listed in [shared/start.js](shared/start.js).
In Queen, choose **Pause** or **Resume** beside **Run timeline** to control new starts. Running jobs continue.
Scroll or pinch to zoom. While **Live** is green, the right edge follows the clock at every zoom level.
Drag the ruler or a run to the right to see earlier work. In history, zoom around the pointer.
Drag left to the latest time or click **Live** to follow again. Clicking a run still opens its details.
With the ruler focused, use the arrow keys to move, + or − to zoom and End to return to now.
Hover or focus a computer for its hardware and job limits. Select it to open
Resources, Memory or Connection. Memory shows the machine booking budget, booked and available
GB, physical RAM protection thresholds and recording settings. Resources shows Windows Commit
separately and links to the budget editor.
The example starts Windows at 5 seconds and Mac at 10 seconds. Global holds the timeline
display and project codes. The shared reading formatters live in `shared/words.js`.

| Layout | Files in the same folder |
|---|---|
| [Queen](queue/queue.html) | `queue.js` keeps separate filters for the timeline and the queue. `list.js`, `menu.js` and `drag.js` handle rows, actions and ordering. `timeline.js`, `schedule.js`, `memory.js` and `resize.js` draw the time axis, job rows, resource meters and memory readings and set lane heights. `queue.css`, `axis.css` and `dusk.css` style these parts. |
| [Jobs](jobs/jobs.html) | `jobs.js` owns search, selection and the inspector. `detail.js` draws batch runs, parameters, controls and logs. `jobs.css` and `dusk.css` style both panes. |
| [Projects](projects/projects.html) | `projects.js` and `projects.css` group jobs and storage by project and link to the other pages through the window. |
| [Files](files/files.html) | `files.js` keeps the same selection across the list, tree and removal review. `files.css` and `dusk.css` style both views. |
| [Settings](settings/settings.html) | `settings.js` edits computer limits, connections, recording and timeline preferences. `settings.css` and `dusk.css` style the cards and controls. |

## How the preview works

- [app.html](app.html) owns the frame. `shared/start.js` requests each layout once in a temporary
  frame and loads its scripts in order. `shared/layout.js` sends inert HTML to the requesting window
  so a browser can open local files without fetching them. On a direct visit it opens the app
  with that page selected.
- `shared/window.js` handles navigation, the time range, commands and undo. `shared/rail.js`
  draws computer status. `shared/sample-engine.js` provides the queue and
  [sample scenes](../README.md#look-at-the-design). Switching pages keeps their state.
- `shared/page.js` builds and updates elements and icons. `shared/words.js` formats values.
  `shared/jobs.js`, `shared/job-controls.js` and `shared/jobs.css` share job groups and actions.
  `shared/storage.js` and `shared/storage.css` provide the storage chart.
- `shared/look.css` defines the colours and dimensions [used by both desktop apps](../ARCHITECTURE.md#rules).
  `shared/dusk.css` styles the dark frame and sidebar. `shared/icon.svg` is the app icon artwork.
  [previews/](previews/) contains reference screenshots. They are not editable page layouts.
- [export-example.mjs](export-example.mjs) captures the simulated engine at a fixed time for
  [the native example](../backend/pages/example/afternoon.json). It never reads experimental layouts.

## Layout audit and A/B

[The audit host](index.html) uses `host.css` and `host.js` to set the actual frame size. Select a preset
or enter a width and height. Switch between Dark and Light without losing filters. The light palette
in `shared/review.css` is for inspection only. Both desktop products use the dark design.

Choose **Check layout** after changing a filter or opening a dialog. `shared/audit.js` measures
document and frame overflow, visible text below 11 px and horizontally clipped labels. An ellipsis
can be intentional. This check does not verify all overlaps, contrast or native window behavior.
See [visual checks](../docs/testing.md#visual-checks) for the desktop review.

Choose **A/B** to open two independent copies of the current page. The host loads `compare.js`
only here. Change each pane's dimensions separately, or select **Link sizes** to match them.
**Fit** scales the views for display. **100% · Scroll** keeps them at full size.

To compare an experiment, enter its relative path in **B test** and choose **Load test**.
The path must follow `test/YYYY-MM-DD-test-<topic>/name.html`. Check B for load errors because
the browser cannot confirm that the local file exists. **Use app** restores the current page in B.
**Close** returns to the original preview with its selections intact. The two copies start with
fresh sample data and do not share edits. No experiment loads automatically.
