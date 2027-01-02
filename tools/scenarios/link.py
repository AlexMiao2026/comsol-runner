"""A disposable stdio bridge. Drop a specific frame without interrupting a worker."""
import json
import os
import subprocess
import sys
import threading
from pathlib import Path


def relay(root):
    offline = root / "offline"
    if offline.exists() or len(sys.argv) != 1:
        return 1
    options = json.loads((root / "link.json").read_bytes())
    env = dict(os.environ)
    env.pop("COMSOLQ_LAB_PYTHON", None)
    if options["ssh"]:
        env.update(options["client"])
        command = options["ssh"]
    else:
        env.update(options["env"])
        command = [options["cli"], "bridge"]
    bridge = subprocess.Popen(command, env=env, cwd=root, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0)
    closed = threading.Event()
    pending = set()

    def drop(name):
        offline.touch()
        (root / ("hit-" + name)).touch()
        (root / ("drop-" + name)).unlink()

    def copy(reader, writer, from_queue):
        try:
            while prefix := reader.read(1):
                attachment = b""
                if prefix == b"\0":
                    size = reader.read(4)
                    length = int.from_bytes(size, "big")
                    if len(size) != 4 or not 0 < length <= 768 * 1024 + 1:
                        break
                    attachment = prefix + size + reader.read(length)
                    prefix = b""
                line = prefix + reader.readline()
                if not line.endswith(b"\n"):
                    break
                if offline.exists():
                    break
                if (root / "drop-transfer").exists() or (root / "drop-reply").exists():
                    frame = json.loads(line)
                    call = frame.get("call", {})
                    if from_queue and call.get("method") == "transfer.read" and (root / "drop-transfer").exists():
                        if call["body"]["cursor"]["offset"] > 0:
                            drop("transfer")
                            break
                    if not from_queue and call.get("method") == "gateway.ask" and call["body"].get("inputs"):
                        pending.add(call["id"])
                    if from_queue and frame.get("reply", {}).get("id") in pending and (root / "drop-reply").exists():
                        drop("reply")
                        break
                writer.write(attachment + line)
                writer.flush()
        except (BrokenPipeError, OSError):
            pass
        finally:
            closed.set()

    for pipe in [(sys.stdin.buffer, bridge.stdin, True), (bridge.stdout, sys.stdout.buffer, False)]:
        threading.Thread(target=copy, args=pipe, daemon=True).start()
    closed.wait()
    if bridge.poll() is None:
        bridge.terminate()
        try:
            bridge.wait(timeout=3)
        except subprocess.TimeoutExpired:
            bridge.kill()
            bridge.wait()
    return 0


if __name__ == "__main__":
    # A bridge can lose its socket while its other reader is still blocked on stdin.
    os._exit(relay(Path(__file__).resolve().parent))
