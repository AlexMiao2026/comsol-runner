# Python queue measurements

These measurements cover a Windows x86-64 Queen and a macOS ARM64 helper.
They use [the private lab](../tools/python_jobs/README.md), the test build of the
queue engine at `3237c07` and the [benchmark](../tools/python_bench/README.md). The Python
interpreters were 3.13.17 and 3.13.18 respectively. Each machine had a separate
native environment with NumPy 2.2.6, SciPy 1.15.3, Shapely 2.1.1, scikit-image
0.25.2 and threadpoolctl 3.6.0. No installation or environment copying was timed.
These results precede the separate SSH changes in `053f912`. Retest after
transport changes before using these numbers as a capacity estimate.

## Correctness before timing

- A real two-host check exercised 17 runs, including a Windows Java solve mixed
  with Python and a deliberately failing script. Two clients each fetched a fast
  batch member before its slower sibling finished. The observed overlap was
  3.005 s on Windows and 3.007 s on Mac. Attempt intervals overlapped across
  computers on the Queen clock. Both scripts checked input and output SHA-256.
- Both hosts produced the same printed peak, 0.113955195035, for the example
  FEM problem. Both residuals were 9.54e-12. A separate paired calibration
  checked the full output arrays, experiment labels, CPU time, peak memory,
  local module loading, five input formats and the installed library versions.
- Reopening a watch replayed six events. Cancelling a running job and rerunning
  it preserved the old job. A lost submit reply returned the same ID on retry.
  Changing its contents with the same key failed. Both computers rejected a
  missing dependency.
- The optimization client was terminated after its first three submissions.
  One saved ID was removed to simulate losing the receipt. Restarting the client
  recovered the ID, finished three evaluations per strategy and kept exactly
  nine distinct jobs. A further restart left the checkpoint unchanged.

## Throughput

Each member booked one core and 1 GB. It performed 96 dense matrix products
(768 by 768) and 1,024 real 2D FFTs (512 by 512). The interval starts at the first
submit and ends when wait reports completion, including the automatic return to
Windows. The separate client fetch is excluded. Each cell gives **jobs per second**
and wall seconds. Each row is one trial per placement. The last column runs the
listed count on **each** computer, with a separate submission per computer.

| Jobs per computer | Windows | Mac | Both together |
| ---: | ---: | ---: | ---: |
| 1 | 0.171 (5.86 s) | 0.696 (1.44 s) | 0.393 (5.09 s) |
| 2 | 0.356 (5.61 s) | 1.286 (1.56 s) | 0.745 (5.37 s) |
| 4 | 0.674 (5.93 s) | 2.095 (1.91 s) | 1.546 (5.18 s) |
| 8 | 0.966 (8.28 s) | 2.740 (2.92 s) | 2.620 (6.11 s) |

All 12 trials reached the requested overlap, including the conservative combined
clock bound of 16 simultaneous numerical jobs. An earlier run coincided with
another project's tests and was excluded from these rates. The repeat found
no competing builds at the start and end. These are short samples on shared
computers. A fixed split waits for the slower host. Here the Mac finished eight
jobs in less than half the time taken by the combined trial. For continuous
work, refill freed slots as individual results arrive.

Across 30 numerical jobs per host the highest process CPU seconds per wall
second for matrix products and FFTs were 1.0002 and 1.0063 on Windows, and
0.9997 and 0.9996 on Mac (rounded up). Both Windows OpenBLAS pools reported
one thread. Accelerate exposed no pool count through threadpoolctl. The process
measurements still covered its native work. Peak reported RAM reached 93 MB
and 83 MB respectively. All runs passed the configured limit check. CPU times
are averages over kernels. They cannot exclude brief bursts. The environment
settings do not impose an OS quota on arbitrary subprocesses or custom pools.

## Cost of a short job

Medians of three echo trials per host and size, in milliseconds. Submit includes
the CLI, preparation and queue acknowledgement. Total includes submit and wait.
The extra fetch copies the finished result from the Queen into a client folder.

| Placement | Input and same-size output | Submit | Total | Extra fetch |
| --- | --- | ---: | ---: | ---: |
| Windows | 4 KiB | 72.9 | 410.8 | 42.9 |
| Windows | 1 MiB | 105.7 | 470.8 | 64.9 |
| Mac | 4 KiB | 61.2 | 567.8 | 42.7 |
| Mac | 1 MiB | 76.7 | 1258.7 | 67.4 |

After subtracting submission and script time per trial, the median residual
grew from 239.6 to 289.4 ms locally and from 499.1 to 1177.4 ms remotely.
The extra increase was about 628 ms for the larger round trip. This includes
dispatch, file checks and worker startup. It is not a wire speed measurement.
The median of 30 local SQLite transactions was 1.26 ms, including 1.02 ms for
commit with WAL and FULL sync. The scratch transactions wrote submission,
file, job, input and event records. They excluded file copies and engine work.

## Reusing Python

Five cold interpreter starts within a single job were compared with one process
handling the same five fixed, seeded requests. Each request multiplies two 512 by
512 arrays 16 times. Results matched per seed. Times below are milliseconds.
Startup and imports are medians of the five fresh processes. Totals include pipe
traffic and process exit. Operating system file caches were left enabled.

| Host | Startup | NumPy | SciPy with FFT | Five processes | One process | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Windows | 52.1 | 185.9 | 600.0 | 5426.7 | 1808.2 | 3.00x |
| Mac | 16.4 | 29.0 | 118.1 | 1223.0 | 244.1 | 5.01x |

State crossed requests. An environment value written by a failing request was
visible to its successor. Replacing the interpreter removed it. Keep the current
one-process-per-attempt policy for submitted scripts. For a future opt-in pool,
limit reuse to an approved, versioned operation. Key each pool by operation hash,
interpreter and package versions, machine and core limit. Lease a worker to one
attempt at a time. Give each attempt its own files, RNG seed, result manifest and
journal cursor. Keep each reservation until exit or a verified reset. Recycle on
cancellation, exceptions, failed checks, age, memory growth or environment change.
Quarantine incomplete results and recover through the existing attempt protocol.
Repeat the comparison with real workloads and failure injection before enabling
reuse. This experiment only measures a fixed operation inside a test job.

## History and the desktop

Importing 12,000 synthetic timeline entries into a 74-run queue took 569 ms.
The median of three warm `timeline --slots --json` queries grew from 39.4 ms
to 4299.5 ms. With `--span 15`, only 941 clips remained visible, but the warm
median was still 4248.5 ms. The CLI loads the complete timeline in pages of
60 before building the view. Times include CLI startup, page requests, the
shared Rust view, serialization and reading stdout. This full query differs
from incremental updates in an open desktop window.

The Windows React bundle was also exercised in headless Chromium at 1464 by 960.
A local fixture supplied captured queue views through a simulated window bridge.
The time runs from delivering the decoded view until all expected clip elements
exist and a layout read completes. It excludes native label placement, JSON parsing,
networking and final paint. The median of three transitions after a warmup was
68.2 ms for 74 clips and 492.7 ms for 12,074. The first large view took 767 ms.
For a separate transition to
the 15-minute view with 941 clips, the median was 99.8 ms. These numbers
measure the Windows frontend only. They do not predict SwiftUI
frame times. Keep interactive views time-bounded. A full-history export is a
separate workload. A useful follow-up is to measure server-side time windows
and aggregated clips before changing how individual jobs can be selected.
