# Design experiments

Keep each active experiment in `YYYY-MM-DD-test-<topic>/` under this folder. Name the specific
purpose, such as testing narrower queue columns. Keep its HTML entry and all test-only assets,
styles and scripts together in that folder.

Add a README there with the date, hypothesis, baseline page and revision, entry file, differences,
and status or result. Use **A/B** in [the layout audit](../index.html) and point B explicitly to
`test/YYYY-MM-DD-test-<topic>/name.html` relative to the design folder.

Do not register experiments as pages or use them in the app, example export or packaging.
Apply an approved change to the current page in place. Retire completed experiments and keep
their history in Git.
