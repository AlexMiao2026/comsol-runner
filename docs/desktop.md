# Desktop measurements

Build the Dist tier with Builder. Close any existing runner window. Run on a quiet desktop, separately
from tests and other builds. Pass the Dist executable on Windows or the app bundle on macOS.

```text
py -3 -B tools/desktop/measure.py "tools/builder/out/tiers/dist/COMSOL runner-Dist.exe"
python3 -B tools/desktop/measure.py "<path printed by Builder>/COMSOL runner-Dist.app"
```

Each run creates a fresh paused database using the database test generator. It has 12,200 jobs,
92,391 files, no job inputs and no enabled helpers. The probe owns its engine, window and temporary
home. Keep Queen visible. The probe hides or minimizes its own window for the second interval.
Discard a run if other tests, builds or user interaction overlap it. Expect about 90 seconds.

CPU is elapsed process CPU time divided by wall time, in percent of one logical core.
Memory is the mean of two endpoint readings in MiB. Windows uses private working set and includes
WebView2 descendants. macOS uses physical footprint. Compare only like builds on the same host.
The last column reports the window separately from the engine.

- Windows GPU time sums matching per-process GPU engine counters. Concurrent engines can overlap.
  Board power samples from NVIDIA cover all programs. They cannot establish the app's power draw.
- macOS energy is the process counter from `proc_pid_rusage`, in mJ. GPU load samples cover the device.
  These snapshots cannot attribute GPU work to a particular app.
- A zero can reflect counter resolution. One short run gives a reference, not a long-term average.
  Repeat questionable differences. Check the visible state and the hidden state separately.

## Runs

| Stage | System | State | Seconds | Window CPU % | Window MiB | Engine CPU % | Engine MiB | Window GPU ms or energy mJ |
|---|---|---|---:|---:|---:|---:|---:|---:|
| Base 4f98e52 | macOS 27.4 | Visible | 20.005 | 2.124 | 96.60 | 0.024 | 16.18 | 384.848 mJ |
| Base 4f98e52 | macOS 27.4 | Hidden | 20.002 | 0.022 | 112.06 | 0.020 | 16.13 | 1.231 mJ |
| Base 4f98e52 | Windows 11 | Visible | 11.186 | 1.397 | 112.46 | 0.419 | 11.65 | 2.47 ms |
| Base repeat | Windows 11 | Visible | 10.976 | 1.139 | 109.31 | 0.142 | 11.95 | 10.09 ms |
| Base repeat | Windows 11 | Minimized | 10.914 | 0.143 | 93.38 | 0.000 | 11.95 | 0 ms |
| 1. Frame and Queen | Windows 11 | Visible | 10.957 | 0.428 | 105.80 | 0.000 | 11.64 | 4.44 ms |
| 1. Frame and Queen | Windows 11 | Minimized | 10.946 | 0.285 | 81.59 | 0.000 | 11.64 | 0 ms |
| 1. Frame and Queen | macOS 27.4 | Visible | 20.005 | 1.897 | 98.96 | 0.019 | 16.40 | 401.278 mJ |
| 1. Frame and Queen | macOS 27.4 | Hidden | 20.005 | 0.024 | 114.31 | 0.025 | 16.45 | 0.810 mJ |
| 2. Projects | Windows 11 | Visible | 11.156 | 0.700 | 106.78 | 0.140 | 11.66 | 4.74 ms |
| 2. Projects | Windows 11 | Minimized | 11.136 | 0.421 | 92.58 | 0.421 | 11.67 | 0 ms |
| 2. Projects | macOS 27.4 | Visible | 20.005 | 2.078 | 99.52 | 0.024 | 16.20 | 397.116 mJ |
| 2. Projects | macOS 27.4 | Hidden | 20.003 | 0.024 | 114.64 | 0.022 | 16.16 | 2.028 mJ |
| 3. Files | Windows 11 | Visible | 11.268 | 1.525 | 109.82 | 0.139 | 11.75 | 2.03 ms |
| 3. Files | Windows 11 | Minimized | 11.176 | 0.419 | 92.85 | 0.000 | 11.75 | 0 ms |
| 3. Files* | macOS 27.4 | Visible | 20.004 | 2.191 | 99.52 | 0.026 | 16.34 | 347.342 mJ |
| 3. Files* | macOS 27.4 | Hidden | 20.003 | 0.022 | 114.68 | 0.022 | 16.34 | 1.807 mJ |
| 3. Files repeat | macOS 27.4 | Visible | 10.005 | 2.089 | 101.99 | 0.025 | 16.20 | 143.609 mJ |
| 3. Files repeat | macOS 27.4 | Hidden | 10.002 | 0.164 | 110.02 | 0.032 | 16.24 | 4.957 mJ |
| 4. Refresh | Windows 11 | Visible | 11.201 | 8.649 | 109.54 | 0.279 | 11.65 | 3.67 ms |
| 4. Refresh | Windows 11 | Minimized | 11.106 | 0.281 | 96.08 | 0.281 | 11.64 | 0 ms |
| 4. Refresh* | macOS 27.4 | Visible | 20.001 | 2.050 | 99.61 | 0.021 | 16.01 | 385.844 mJ |
| 4. Refresh* | macOS 27.4 | Hidden | 20.001 | 0.027 | 114.95 | 0.020 | 16.06 | 3.732 mJ |
| 4. Refresh repeat* | macOS 27.4 | Visible | 20.005 | 2.086 | 98.42 | 0.027 | 16.34 | 253.876 mJ |
| 4. Refresh repeat* | macOS 27.4 | Hidden | 20.003 | 0.019 | 113.68 | 0.017 | 14.00 | 0.941 mJ |
| 4. Refresh short | macOS 27.4 | Visible | 10.005 | 1.978 | 102.11 | 0.020 | 16.01 | 132.750 mJ |
| 4. Refresh short | macOS 27.4 | Hidden | 10.005 | 0.119 | 110.23 | 0.028 | 16.06 | 11.127 mJ |
| 4. Refresh repeat* | macOS 27.4 | Visible | 20.005 | 2.056 | 100.15 | 0.023 | 16.22 | 311.098 mJ |
| 4. Refresh repeat* | macOS 27.4 | Hidden | 20.005 | 0.021 | 115.43 | 0.021 | 16.27 | 1.181 mJ |
| 4. Refresh final | macOS 27.4 | Visible | 20.005 | 2.047 | 100.53 | 0.022 | 16.20 | 339.035 mJ |
| 4. Refresh final | macOS 27.4 | Hidden | 20.003 | 0.024 | 115.86 | 0.020 | 16.25 | 1.411 mJ |

\* Excluded from comparisons. A compiler was present at the end of these Mac runs. Compare energy over equal durations.

Use `--seconds 10` on Windows and the 20 second default on macOS for the short runs.
Set `DESKTOP_CPU_DETAIL=1` on Windows to also see CPU by WebView2 process role. Collection overhead is
included in elapsed time. The first Windows minimized interval and a first pass of stage 1
overlapped other builds. The Windows base repeat used the saved original binaries.
The new sidebar caps each trace at 90 points. The Mac sample shows an extra 2.36 MiB
and 16.43 mJ in front despite lower CPU. The final 20 s Mac run used 3.93 MiB more than the base in front, with 45.813 mJ less process
energy. Hidden energy was 0.180 mJ higher. In the short runs the corresponding foreground
energy fell from 143.609 to 132.750 mJ and hidden energy rose from 4.957 to 11.127 mJ.
These are individual samples. They do not establish a durable reduction in power use.

From stage 3 the Builder App selects the registered worktrees. These contain additional local
engine changes. Treat engine and whole-system comparisons across this boundary with care.
The Windows board samples rose from about 30 W at baseline to 55–66 W in stage 3 even though
the process GPU counters measured 2.03 ms visible and zero minimized.

## Windows paired runs

The first stage 4 sample had 1,013,237 B of window process reads in 11.201 seconds and a CPU
spike. Repeat with 20 seconds per interval on the same host. Each launch gets a new WebView2 home.

| Order | Build | State | Seconds | Window CPU % | Window MiB | Engine CPU % | Engine MiB | Window GPU ms |
|---|---|---|---:|---:|---:|---:|---:|---:|
| 1 | Base | Visible | 21.211 | 1.694 | 107.07 | 0.221 | 11.73 | 5.67 |
| 1 | Base | Minimized | 21.100 | 0.518 | 71.82 | 0.074 | 11.71 | 0 |
| 2 | Refresh | Visible | 21.172 | 3.542 | 106.35 | 0.148 | 11.79 | 8.04 |
| 2 | Refresh | Minimized | 21.105 | 0.740 | 72.34 | 0.296 | 11.77 | 0 |
| 3 | Refresh | Visible | 21.113 | 1.924 | 107.06 | 0.370 | 11.72 | 4.18 |
| 4 | Base | Visible | 21.177 | 1.918 | 105.56 | 0.148 | 11.96 | 4.53 |
| 4 | Base | Minimized | 21.131 | 0.592 | 71.04 | 0.000 | 11.95 | 0 |

Order 3 completed the visible interval before an external build interrupted the minimized
interval. Order 4 ran after the build. The visible CPU difference was 1.848 percentage points
in the first pair and 0.006 in the reverse order. Neither CPU nor GPU shows a consistent saving.
In the second pair the renderer used 0.740% on Refresh and 0.959% on Base, the GPU process used
0.740% and 0.590% CPU, and the native window used 0.148% and 0.000%.

## What is covered

These runs measure a paused Queen and a hidden window. They do not measure solver work, scrolling
latency or the cost of a global file sort. File list tests exercise a 300-file manifest, loading
one folder for the first page, reading the others on a global sort, then releasing the index on
exit and restoring the selection and page on return. Explicitly selecting all files still needs
the exact paths for copy and cleanup. Memory chart labels update independently of the geometry.
