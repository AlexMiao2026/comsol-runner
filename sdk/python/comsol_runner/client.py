"""Keep scheduling, job identity and file transfers in the queue."""

import csv
import os
import re
import tempfile
from collections.abc import Mapping
from contextlib import closing
from pathlib import Path
from time import monotonic

from .transport import Command


def _items(value):
    return (value,) if isinstance(value, (str, os.PathLike)) else tuple(value)


def _ids(job):
    ids = _items(job)
    if not ids or any(not re.fullmatch(r"J[1-9][0-9]*(?:\.[1-9][0-9]*)?", i) for i in ids):
        raise ValueError("Choose one or more job IDs such as J141 or J142.4.")
    return tuple(dict.fromkeys(ids))


def _remaining(deadline):
    if deadline is None:
        return None
    seconds = deadline - monotonic()
    if seconds <= 0:
        raise TimeoutError("The job query or watch reached its deadline.")
    return seconds


def _options(**options):
    return [word for key, value in options.items() if value is not None
            for word in ("--" + key.replace("_", "-"), str(value))]


def _parameters(row):
    if not isinstance(row, Mapping):
        raise TypeError("Pass parameters as a mapping.")
    for key, value in row.items():
        if not isinstance(key, str) or not key or key.startswith("-") or "=" in key:
            raise ValueError(f"Invalid parameter name {key!r}.")
        if not isinstance(value, (str, int, float)):
            raise TypeError(f"Pass a string or number for {key}.")
    return {key: str(row[key]) for key in sorted(row)}


def _write_rows(path, rows):
    columns = None
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream)
        for position, row in enumerate(rows, 1):
            if position > 10_000:
                raise ValueError("Submit at most 10000 runs at a time.")
            params = _parameters(row)
            if columns is None:
                columns = params.keys()
                if not columns:
                    raise ValueError("Give the batch at least one parameter.")
                writer.writerow(columns)
            if params.keys() != columns:
                raise ValueError(f"Batch row {position} has different parameter names.")
            writer.writerow(params.values())
        if columns is None:
            raise ValueError("Give the batch at least one row.")


class Runner:
    """Use a local comsolq command in the caller's project. Timeouts are in seconds."""

    def __init__(self, executable="comsolq", *, cwd=None, env=None, timeout=60):
        self._cli = Command(executable, cwd, env, timeout)

    def submit(self, script, params=None, **options):
        """Submit one script. Keep the same request_id for a repeat after a lost reply."""
        values = _parameters({} if params is None else params)
        return self._submit(script, [f"{key}={value}" for key, value in values.items()], **options)

    def submit_batch(self, script, rows, **options):
        """Submit one CSV batch from an iterable of parameter mappings."""
        with tempfile.TemporaryDirectory(prefix="comsolq-") as folder:
            path = Path(folder).absolute() / "runs.csv"
            _write_rows(path, rows)
            return self._submit(script, ["--runs", str(path)], **options)

    def _submit(self, script, values, *, request_id=None, environment="default",
                requires=(), inputs=(), outputs=(), machine=None, cores=None, memory=None,
                project=None, priority=None, name=None, force=False, dry_run=False, retries=None):
        args = ["submit", os.fspath(script), *values, "--python", environment]
        packages = _items(requires)
        if packages:
            args.extend(("--requires", ",".join(packages)))
        for flag, names in (("--input", inputs), ("--output", outputs)):
            for value in _items(names):
                args.extend((flag, os.fspath(value)))
        args.extend(_options(request_id=request_id, machine=machine, cores=cores, memory=memory,
                             project=project, priority=priority, name=name, retries=retries))
        if force:
            args.append("--again")
        if dry_run:
            args.append("--dry-run")
        return self._cli.call(*args)["data"]

    def query(self, job, *, log=False):
        """Return detailed records, including jobs outside the recent list."""
        return self._query(_ids(job), log=log)

    def _query(self, ids, *, log=False, deadline=None):
        flags = ["--log"] if log else []
        limit = deadline
        if self._cli.timeout is not None:
            command_deadline = monotonic() + self._cli.timeout
            limit = command_deadline if deadline is None else min(command_deadline, deadline)
        records = {}
        for group in self._cli.show_groups(ids, flags):
            reply = self._cli.call("show", *group, *flags, timeout=_remaining(limit))
            # Multiple selectors can resolve to the same member or replacement.
            for row in reply["data"]["jobs"]:
                records[row["id"]] = row
        return list(records.values())

    def wait(self, job, *, timeout=1500):
        """Read one wait report, including its status code and intermediate notices."""
        if not isinstance(timeout, int) or timeout < 0:
            raise ValueError("Use a nonnegative whole number of seconds.")
        reply = self._cli.call("wait", *_ids(job), "--for", f"{timeout}s",
                               accepted=(0, 1, 3, 4, 6), timeout=timeout + self._cli.timeout)
        return {**reply["data"], "code": reply["code"]}

    def fetch(self, job, to, *, only=None, replace=False):
        """Copy results or selected file kinds. Keep notes and exit code on partial copies."""
        kinds = () if only is None else _items(only)
        if any(kind.startswith("-") for kind in kinds):
            raise ValueError("Give file kinds, such as results or logs.")
        args = ["fetch", *_ids(job), *kinds, "--to", os.fspath(to)]
        if replace:
            args.append("--replace")
        reply = self._cli.call(*args, accepted=(0, 1, 3, 4))
        return {**reply["data"], "code": reply["code"]}

    def cancel(self, job, *, note=None):
        """Request a stop. Use query or wait to check for the final state."""
        return self._cli.call("stop", *_ids(job), *_options(note=note))["data"]

    def retry(self, job, *, machine=None, cores=None, memory=None, priority=None, retries=None):
        """Start a replacement from saved inputs, stopping any selected active job."""
        options = _options(machine=machine, cores=cores, memory=memory, priority=priority, retries=retries)
        return self._cli.call("again", *_ids(job), *options)["data"]

    def machines(self):
        return self._cli.call("machine")["machines"]

    def environments(self):
        return self._cli.call("python")["pythonEnvironments"]

    def queue(self):
        return self._cli.call("list")

    def watch(self, job=None, *, cursor=None, timeout=None):
        """Stream resumable JSON events. An optional selection filters jobs and removals."""
        ids = None if job is None else set(_ids(job))

        def selected(value):
            return value in ids or value.partition(".")[0] in ids

        with closing(self._cli.events(cursor, timeout)) as events:
            for event in events:
                if ids is not None:
                    event["jobs"] = [row for row in event["jobs"] if selected(row["id"])]
                    event["removed"] = [key for key in event["removed"] if selected(key)]
                    if event["type"] == "update" and not (event["jobs"] or event["removed"]):
                        continue
                yield event

    def completed(self, job, *, cursor=None, timeout=None):
        """Yield each finished member once per call, including failures and stops."""
        ids = _ids(job)
        deadline = None if timeout is None else monotonic() + timeout
        delivered = set()
        pending = {}

        def reconcile():
            # A recent snapshot can omit ended members. Show also resolves replacements.
            pending.clear()
            for row in self._query(ids, deadline=deadline):
                key = row["id"]
                if key in delivered:
                    continue
                if row["state"] in ("done", "failed", "stopped"):
                    delivered.add(key)
                    yield row
                else:
                    pending[key] = row["params"]

        yield from reconcile()
        if not pending:
            return
        with closing(self.watch(cursor=cursor, timeout=_remaining(deadline))) as events:
            for event in events:
                # A replayed stop may already have been undone while this client was offline.
                check_stop = event.get("replayed") and any(
                    row["id"] in pending and row["state"] == "stopped" for row in event["jobs"]
                )
                if check_stop or event["type"] == "snapshot" or not pending.keys().isdisjoint(event["removed"]):
                    yield from reconcile()
                else:
                    for row in event["jobs"]:
                        key = row["id"]
                        if key in pending and row["state"] in ("done", "failed", "stopped"):
                            delivered.add(key)
                            yield {**row, "params": pending.pop(key)}
                if not pending:
                    return
