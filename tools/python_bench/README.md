# Python queue measurements

Use a quiet test Queen with an empty queue and disposable job storage. Run after the build,
away from other tests. The registered environment on each host needs NumPy and SciPy.
Optional threadpoolctl adds native pool settings. Nothing is installed. Allow eight CPU
slots and 8 GB of bookable RAM per host for the default counts, plus system headroom.
Use the [private two-host harness](../python_jobs/dual.py) for a Windows Queen and a Mac
helper. Supply its options, run history source and CPU limit as for the other lab runs.
Pass this command after its separator in PowerShell.

```powershell
py -3 -B tools/python_bench/run.py --cli '{cli}' --root '{root}/bench' --local '{local}' --remote '{remote}'
```

For a separately prepared test Queen, set COMSOLQ_HOME to its test home and replace the
placeholders with an absolute CLI path, a fresh folder outside the runner and machine IDs.
Omit --remote for local-only work. The script refuses the default home and unfinished work.
Results go to stdout and to results.json in the scratch root. The file updates after each
trial and stays there with the fetched measurements. The script never changes machine limits.

```text
Coordinator -> CLI submit -> Queen -> independent one-core scripts -> Queen
            <- CLI fetch <- checked results after wait
```

## Reading a run

- **Throughput** uses --counts 1,2,4,8 per host. Choose --host local, remote, combined
  or all. A combined trial submits one batch to each computer before waiting for both.
  Each member multiplies 768 by 768 double matrices 96 times and performs 1,024 real
  512 by 512 FFTs. One warmup per kernel precedes timing. Use the same --scale multiplier
  for every group compared. The target is a few seconds of numerical work per job.
  Use --repeats for independent trials. Never infer concurrency from batch size.
- **Overlap** measures the intervals from the beginning of the first kernel through
  the end of the second. Read hosts for the peak and time with every member active.
  For combinedLowerBound the helper's clock offset is bounded by Queen dispatch before
  script entry and the Queen's recorded end event after script exit. Each helper interval
  is shortened to the portion guaranteed to overlap its possible placements. This assumes
  a stable clock offset during one trial. Zero means overlap could not be confirmed.
  When fullOverlap is false the same jobs run once more with a common future start,
  using the midpoint of each clock range. This extra overlap trial records the actual
  intervals again. It has no throughput figure because it waits before computation.
  If full concurrency still cannot be verified, the check fails after saving the evidence.
- **Thread use** reports environment limits, package versions, BLAS build metadata where
  available, and process CPU, main thread CPU and wall seconds for each kernel. cpuPerWall
  measures average occupied cores across native threads, including Accelerate. It cannot
  count short bursts or sleeping threads. Check the single-job case on an idle machine
  to avoid mistaking contention for a working limit. More than 110% of wall time plus
  32 ms for timer resolution flags overBudget and fails the measurement.
- **Latency** includes CLI startup in submitMs and fetchMs. queueMs measures Queen-side
  submission timestamp to dispatch, which can overlap the submit call. jobsPerSecond
  counts returned jobs over first submit through final wait, including automatic return.
  Explicit fetch runs afterward. Every result is checked against its stored SHA-256.
- **Transfer** compares three pairs of 4 KiB and 1 MiB random inputs echoed as results.
  The script records the received hash. The caller verifies it and the echoed bytes.
  Compare medians of outsideScriptMs at each size on each host. This residual excludes
  the measured submit call and script body and includes dispatch, launch, copying, checks,
  shutdown and wait. Compare size differences between hosts to estimate added remote
  overhead. It is sensitive to scheduling noise and does not isolate wire time.
- **Database** measures 30 individual metadata transactions in a new scratch database
  with the current schema, WAL and FULL sync. Each writes one submission, original,
  Python job, input description, event and event link. commitMs is inside transactionMs.
  These are local SQLite costs on the scratch volume. They exclude engine and file work.
- **Worker** compares five fresh child interpreters to one processing the same five JSON
  requests in order. Wall totals include startup, imports, pipe traffic and exit. Each
  child reports launch to first script line, NumPy and SciPy FFT imports and solve times.
  The import fields repeat for each request within a process. Compare them once per process.
  The check requires identical seeded results and demonstrates that an environment change
  survives an exception and disappears after recycling. A reusable worker would need
  a trusted fixed operation, private input and output per request, explicit RNG seeds,
  limits on age and memory, and replacement on failure or cancellation. Arbitrary scripts
  retain process isolation. This microbenchmark does not change production execution.
- **History** runs last in the private two-host harness only. It times the Queen schedule
  returned by `timeline --slots` before and after importing 12,000 synthetic Python runs.
  Each sample includes CLI startup, all 60-row page requests, Rust view construction,
  serialization and stdout transfer. Python JSON parsing and desktop rendering are excluded.
  Compare firstMs and the median of three further calls at each size. Check total and
  clips to confirm that the larger history was loaded and displayed in the view data.
  The import adds history only to the disposable lab. Use a new lab for every measurement.

Use --phase throughput, transfer, worker, database or history for a single measurement.
The default runs all applicable phases. Compare the same build and workload on idle hosts.
