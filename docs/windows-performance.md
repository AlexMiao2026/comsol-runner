# Windows desktop follow-up

Build the Dist tier through Builder. With no other runner windows, builds, tests or solvers, run

```text
py -3 -B tools/desktop/measure.py "tools/builder/out/tiers/dist/COMSOL runner-Dist.exe" --windows-inspectors
```

This extends [the desktop procedure](desktop.md) with two inspector pages. Use Node 22.14 or newer.
Only the temporary WebView2 profile opens a loopback debugging port. The probe opens Jobs and
Projects in order, verifies that rows are present, disconnects and waits six seconds before timing
each page. Run without `--windows-inspectors` for Queen and the minimized window. Leave the window
alone during the run. An interruption invalidates the affected interval.

CPU is a percentage of one logical core. Memory is private working set in MiB, averaged over the
two endpoints. Both include the native window and WebView2 descendants. GPU ms sum the matched
GPU engines of those processes. The queue engine is separate. All runs use the same paused queue
of 12,200 jobs and 92,391 files and request 20 seconds per interval.

The two watt columns are **whole-device** readings. For the CPU package, convert the Windows
Energy Meter difference from picowatt-hours to joules. For a supported NVIDIA board, convert
[the NVML energy difference](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html)
from millijoules to joules. Divide by the time between readings. Do not add overlapping RAPL
channels. Missing or reset counters give no result. Desktop activity and sampling itself affect
both meters. These readings cannot measure a saving attributable to this app alone.

| Stage | Window | Seconds | CPU % | MiB | GPU ms | Package W | Board W | Engine CPU % | Engine MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 53457eb | Queen | 21.01 | 1.264 | 105.80 | 28.08 | 26.47 | 27.16 | 0.149 | 11.82 |
| 53457eb | Minimized | 20.962 | 0.894 | 72.35 | 0.00 | 23.66 | 27.71 | 0.298 | 11.89 |
| 53457eb | Jobs | 21.044 | 1.336 | 110.83 | 20.07 | 25.98 | 27.65 | 0.223 | 11.77 |
| 53457eb | Projects | 20.977 | 1.564 | 109.07 | 1.97 | 23.18 | 27.58 | 0.149 | 11.81 |

In the same baseline, the window tree read/wrote 2,003,448/2,008,143 bytes in Jobs and
334,309/352,801 in Projects. These are process I/O counts including pipes, not disk traffic.
In a separate example window at 1440 by 900, four pointer sweeps across all 72 RAM columns
took 175.74 ms of renderer script time and 843.15 ms of renderer task time in total.
Use WebView2 Performance metrics before and after the 288 pointer moves. Check that both
lanes show their own value at the same time and clear the outline when the pointer leaves.

## New baseline at d6a49c2

The measurements above used 53457eb. Repeat on the new engine before applying the window changes.
Keep these series separate. In this series the five running rows are synthetic. No solver runs.

| Stage | Window | Seconds | CPU % | MiB | GPU ms | Package W | Board W | Engine CPU % | Engine MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Base | Jobs | 21.258 | 2.646 | 114.31 | 19.71 | 25.56 | 28.32 | 0.147 | 12.48 |
| Base | Projects | 21.11 | 9.548 | 113.44 | 2.74 | 26.36 | 48.89 | 0.074 | 12.61 |
| Base | Queen | 21.145 | 8.646 | 113.52 | 8.72 | 25.62 | 49.21 | 0.148 | 12.48 |
| Base | Minimized | 21.231 | 1.913 | 101.77 | 0.00 | 29.81 | 55.11 | 0.000 | 12.52 |

The Jobs window tree read 2,176,072 bytes and wrote 2,195,677 bytes. Projects had 20,799,706 bytes
of reads, with 6.661% CPU in the browser process alone. Board power changed substantially between
pages. Treat the per-process CPU and GPU readings as short samples and compare repeated runs.
The example hover test took 181.19 ms of script and 868.77 ms of task time for 288 moves.

## Stage 1. Jobs and Projects

A first prototype skipped idle lists. It missed the fixture's five running rows. The watch
socket on the original baseline showed 281 live jobs, with no changed jobs or next-up lists in
the next six pulses. Elapsed times still changed. That prototype was discarded.

The Windows channel compares the rendered fields and sends only changes. A change to job choices,
including their order or selection, sends a full frame. The window retains at most one comparison
frame. The serialized job list is limited to 384 KiB and other inspector fields to 64 KiB before
parsing. The size and count limits select a full update. They never truncate the displayed data.
Switching pages discards the previous comparison. The refresh rate is unchanged.

| Stage | Window | Seconds | CPU % | MiB | GPU ms | Package W | Board W | Engine CPU % | Engine MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Inspectors | Jobs | 21.35 | 1.610 | 113.85 | 11.63 | 24.63 | 29.00 | 0.073 | 12.20 |
| Inspectors | Projects | 21.406 | 12.628 | 111.53 | 9.68 | 29.58 | 45.59 | 0.073 | 12.37 |

Jobs read 148,872 bytes and wrote 153,669 bytes. The Projects sample used more CPU and GPU than
the initial baseline. Its browser process alone used 5.110% and the window tree read 16,590,037
bytes. Both inspector pages used less private memory in this run. These figures cannot establish
a general saving across pages. In a separate test, changing a queued job's priority updated the
selection. Project focus survived chart updates, navigation and a reload.

The earlier 53457eb comparison gave Jobs 1.774% and 1.783% CPU and 107.85 and 106.84 MiB,
against a repeated baseline of 2.598% and 111.07 MiB. Projects ranged from 4.538% to 6.253%
against 5.517%. Those runs used the older engine and are excluded from this comparison.

### Repeat in reverse order

Run the Stage 1 build before the base build with the same engine and a fresh profile per run.
Discard interrupted runs. The two Jobs samples in this pair read 165,624 and 2,005,960 bytes
and wrote 185,230 and 2,010,655 bytes, respectively.

| Stage | Window | Seconds | CPU % | MiB | GPU ms | Package W | Board W | Engine CPU % | Engine MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Inspectors repeat | Jobs | 21.134 | 1.331 | 109.69 | 11.16 | 23.35 | 38.47 | 0.148 | 12.48 |
| Inspectors repeat | Projects | 21.203 | 4.127 | 106.69 | 7.50 | 20.82 | 27.46 | 0.147 | 12.54 |
| Base repeat | Jobs | 21.208 | 1.326 | 110.92 | 10.72 | 27.11 | 41.15 | 0.074 | 12.70 |
| Base repeat | Projects | 21.115 | 5.106 | 108.13 | 7.30 | 22.27 | 27.05 | 0.000 | 12.87 |

The Jobs read volume fell by 93% and 92% across the two comparisons. Private working set for
both inspectors was 0.46 to 1.91 MiB lower. CPU did not consistently improve. Projects used
6.94 and 0.20 ms more GPU time per interval. During the repeat its browser process accounted
for 3.316% of one core on Stage 1 and 3.700% on Base. Avoid attributing that work to a specific
page component.

## Stage 2. Queen RAM history

Pointer movement updates just the RAM strips across lanes. Each strip keeps its own reading,
accessible description and native tooltip. All 72 hit targets remain, including empty intervals.
Only the previous and current targets need changes to the outline and tooltip. Job clips and
lane dividers stay in place. Live data continues updating at the original rate.

Repeat the same four sweeps in a 1440 by 900 example window with both lanes visible.
The table gives cumulative WebView2 renderer times for 288 moves per launch.

| Order | Build | Script ms | Task ms | Layout ms | Layout count |
|---|---|---:|---:|---:|---:|
| 1 | Timeline | 104.36 | 780.27 | 65.50 | 288 |
| 2 | Inspectors | 181.89 | 873.07 | 67.60 | 288 |
| 3 | Timeline | 104.20 | 769.92 | 66.53 | 288 |

Script time fell by about 43% and renderer task time by 11 to 12%. These totals measure renderer work.
Event latency and frame rate were outside this test. Hover and pointer exit screenshots matched exactly.
The same test checked both tooltips and outlines, lane resizing, zoom, pan and return to live.

The next samples use the large queue with the pointer at rest. The earlier baseline ran at
a different display scale. Compare each pair below at the same scale. The second pair reverses the order.

| Stage | Window | Seconds | CPU % | MiB | GPU ms | Package W | Board W | Engine CPU % | Engine MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Timeline | Queen | 21.173 | 0.886 | 107.05 | 5.86 | 23.38 | 47.01 | 0.443 | 12.34 |
| Timeline | Minimized | 21.138 | 1.774 | 75.33 | 0.00 | 20.32 | 27.19 | 0.074 | 12.39 |
| Base repeat | Queen | 21.272 | 1.102 | 107.91 | 6.31 | 25.70 | 48.03 | 0.294 | 12.27 |
| Base repeat | Minimized | 21.013 | 0.744 | 73.97 | 0.00 | 21.84 | 28.09 | 0.149 | 12.27 |
| Base second pair | Queen | 21.136 | 1.552 | 106.68 | 5.93 | 21.37 | 47.80 | 0.074 | 12.41 |
| Base second pair | Minimized | 21.183 | 0.664 | 73.33 | 0.00 | 21.79 | 27.77 | 0.148 | 12.50 |
| Timeline second pair | Queen | 21.184 | 2.139 | 107.87 | 5.86 | 20.54 | 48.15 | 0.221 | 12.32 |
| Timeline second pair | Minimized | 21.167 | 0.738 | 73.69 | 0.00 | 21.50 | 28.26 | 0.295 | 12.46 |

Queen used 0.45 and 0.07 ms less GPU time. The changes in visible CPU and memory went in
opposite directions between pairs. Minimized GPU time and renderer CPU were zero at the
resolution of these counters. Minimized window CPU increased by 1.030 and 0.074 percentage
points and private working set increased by 1.36 and 0.36 MiB. In the first minimized Timeline
run the browser accounted for 1.257% of one core and the window tree read 1,129,718 bytes.
In the second the browser used 0.591% and the tree read 49,308 bytes. The CPU package readings
were lower in both pairs. Board readings varied in direction. These short runs do not establish
a reduction in idle CPU, memory or energy use by the app.

## Verification

```text
Engine -> Rust view -> Windows comparison -> full view or changed fields -> React
Pointer -> selected time column -> each lane's reading, outline and tooltip
```

The full Windows checks passed. The Mac checks on the same backend and unchanged Mac window
passed on retry after two replay checks initially timed out or found a waiting job. No solver
ran. The Windows example was compared to Base at the same display scale across the five pages
at 1440, 960 and 400 CSS pixels wide, plus two Files states. Six pixels on rounded Projects
card edges differed by one level per channel at 960. All other screenshots matched exactly.
The checks also covered sorting all eight file columns, paging, selection across navigation,
tree expansion, search and routes from Projects.
