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

Use `--seconds 10` on Windows and the 20 second default on macOS. Collection overhead is
included in elapsed time. The initial Windows visible interval completed before another build
started. The minimized interval was rejected. The original Dist binaries are retained for a repeat.
