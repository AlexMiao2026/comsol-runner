# Resource pressure in Queen

Started 2027-01-02. Open [pressure.html](pressure.html) or load
`test/2027-01-02-test-resource-pressure/pressure.html` in the B pane of the layout audit.
The baseline is the Queen computer column in `design/queue/schedule.js` at `58247a7`.

Compare a separate pressure line with a right-aligned pressure column at the same width.
Check whether readers can tell a busy CPU from scarce memory, disk or Windows commit space.
Booked cores use the physical total. The job limit is available on hover or focus.
CPU and GPU show utilization. RAM shows used and total GB. Disk and commit show free GB.
The bars fill as resources are used.

The two scenes contain illustrative readings and assessments. CPU, GPU and disk labels are
examples for review. They do not define scheduling rules. No live data or settings are used.
Status is open for review.
