"""One JSON response per command or one JSON object per watch line."""

import json
import os
import subprocess
from threading import Event, Timer


class RunnerError(RuntimeError):
    """A CLI failure. Preserve the full report, including any partial results."""

    def __init__(self, message, code=None, response=None):
        super().__init__(message)
        self.code = code
        self.response = response


def decode(raw, code=None, stderr=b""):
    try:
        value = json.loads(raw.decode("utf-8"))
    except (ValueError, UnicodeDecodeError) as exc:
        detail = stderr.decode("utf-8", errors="replace").strip()
        raise RunnerError(detail or "Expected UTF-8 JSON from comsolq.", code) from exc
    if not isinstance(value, dict):
        raise RunnerError("Expected a JSON object from comsolq.", code, value)
    if "error" in value:
        raise RunnerError(value["error"], value.get("code", code), value)
    return value


class Command:
    def __init__(self, executable, cwd, env, timeout):
        self.executable = os.fspath(executable)
        self.options = dict(cwd=cwd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            env=None if env is None else {**os.environ, **env})
        self.timeout = timeout

    def call(self, *args, accepted=(0,), timeout=None):
        try:
            result = subprocess.run(
                [self.executable, *args, "--json"], stderr=subprocess.PIPE,
                timeout=self.timeout if timeout is None else timeout, **self.options,
            )
        except subprocess.TimeoutExpired as exc:
            raise TimeoutError(f"comsolq {args[0]} did not reply in time.") from exc
        value = decode(result.stdout, result.returncode, result.stderr)
        if result.returncode not in accepted:
            raise RunnerError(value.get("message", "comsolq failed."), result.returncode, value)
        return value

    def events(self, cursor, timeout):
        args = [self.executable, "watch", "--reconnect", "--json"]
        if cursor is not None:
            args.extend(("--after", cursor))
        expired = Event()
        with subprocess.Popen(args, **self.options) as process:
            def expire():
                expired.set()
                process.kill()

            # A deadline must also interrupt a read when the queue is idle.
            timer = None if timeout is None else Timer(timeout, expire)
            if timer:
                timer.daemon = True
                timer.start()
            try:
                # Read on demand. The pipe bounds the backlog for a slow subscriber.
                for line in process.stdout:
                    if expired.is_set():
                        break
                    if not line.endswith(b"\n"):
                        raise RunnerError("Incomplete comsolq watch line.")
                    frame = decode(line)
                    if (frame.get("type") not in ("snapshot", "update")
                            or not isinstance(frame.get("jobs"), list)
                            or not isinstance(frame.get("removed"), list)
                            or not frame.get("cursor")):
                        raise RunnerError("Invalid comsolq watch event.", response=frame)
                    yield frame
                code = process.wait()
                if expired.is_set():
                    raise TimeoutError("The job watch reached its deadline.")
                raise RunnerError("The comsolq watch ended unexpectedly.", code)
            finally:
                if timer:
                    timer.cancel()
                    timer.join()
                if process.poll() is None:
                    process.kill()
