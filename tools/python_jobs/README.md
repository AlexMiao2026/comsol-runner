# Verify Python jobs on two computers

Run from a Windows checkout with a trusted SSH alias for the Mac. Use matching
revisions. Prepare the test binaries on each computer with the build-only step
in [the scenario guide](../../docs/scenarios.md). The lab uses binaries under
`test-lab/debug` in each configured Cargo target directory. It creates a private
Queen, a private helper, independent job folders and a temporary SSH bridge.
The Mac helper never creates a queue database. No production computers are added
or edited. Choose a fresh evidence folder outside the queue.

Set the variables below to the trusted SSH alias, the **Mac** checkout and target
paths, the two **native** Python interpreter paths and a fresh Windows test folder.
Keep interpreter symlinks intact. Follow the [testing guide](../../docs/testing.md)
for CPU limits and run history.

```powershell
$lab = @(
  'tools/python_jobs/dual.py', '--ssh', $aliasName, '--checkout', $macCheckout,
  '--remote-target-dir', $macTarget, '--local-python', $windowsPython,
  '--remote-python', $macPython, '--root', $evidence, '--', $windowsPython, '-B'
)
py -3 -B @lab tools/python_jobs/check.py --cli '{cli}' --root '{root}' --local '{local}' --remote '{remote}'
```

The test starts concurrent clients, submits one batch per computer and fetches each
first result while its sibling runs. It checks overlaps, SHA-256, Auto, disconnect
replay, cancellation, retry, failure, missing packages, lost submission responses,
conflicting requests and a paired small FEM solution. The client needs only Python
for the basic checks. Keep both computers free of competing workloads.

- Add `--science` after the check command to test the pinned versions listed in
  [check.py](check.py). Install them independently in the two approved environments
  first. The check imports a local module, reads JSON, CSV, NPY, NPZ and WKB, checks
  both experiment labels and compares the full returned arrays.
- Add `--with-local-comsol` only for an approved **real** CPU solve on Windows.
  This submits the small [Java example](../../docs/agents/TipSweep.java) and Python
  to the private queue. It never requests a helper solve.
- For performance, use a new evidence folder and substitute the
  [benchmark command](../python_bench/README.md) after `@lab`. Run separately.
- The evidence folder retains the event log, environment report and fetched data.
  Place `--keep` before the separator to retain private run directories as well.
  Those directories can contain source, host details and data. Keep them private.
