# Top-aligned Queen computer lanes

Started 2027-01-02. Open [pressure.html](pressure.html) or load
`test/2027-01-02-test-resource-pressure/pressure.html` in the B pane of the layout audit.
The baseline is the Queen computer column in `design/queue/schedule.js` at `58247a7`.

Check whether a fixed top edge and predictable removal order make narrow lanes easier to scan.
Drag a divider or focus it and press Up, Down, Home or End. Try Full, Mixed and Compact.
The minimum keeps CPU and RAM. Taller lanes add disk, GPU and Windows commit as space permits.
Each computer has its own height. Unsupported readings take no space.

CPU shows utilization, active core equivalents and physical cores. The pressure line includes
the number of cores booked by jobs. Hover or focus CPU to see the job limit. RAM shows used
and total GB. Disk and commit show free GB. The bars fill as resources are used.

Typical and Under load are illustrative scenes. CPU, GPU and disk labels are examples for
review. They do not define scheduling rules. No live data or settings are used.
Status is open for review.
