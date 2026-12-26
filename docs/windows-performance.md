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
