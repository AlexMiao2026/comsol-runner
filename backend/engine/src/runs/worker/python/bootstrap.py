"""Start a staged script in the interpreter managed by the worker."""
import os
import site
import sys

_, cores, params, environment, requires, script = sys.argv
os.environ["COMSOLQ_PARAMS"] = params
os.environ["COMSOLQ_CORES"] = cores
for key in (
    "OPENBLAS_NUM_THREADS",
    "GOTO_NUM_THREADS",
    "MKL_NUM_THREADS",
    "OMP_NUM_THREADS",
    "OMP_THREAD_LIMIT",
    "VECLIB_MAXIMUM_THREADS",
    "NUMEXPR_NUM_THREADS",
    "NUMEXPR_MAX_THREADS",
    "BLIS_NUM_THREADS",
):
    os.environ[key] = cores

# -S delays the environment's .pth files and site hooks until the limits are set.
site.main()

import json
import runpy
import sysconfig

packages = json.loads(requires)
versions = {}
if packages:
    from importlib.metadata import version

    versions = {name: version(name) for name in packages}
runtime = {
    "name": environment,
    "version": sys.version.split()[0],
    "platform": sysconfig.get_platform(),
    "packages": versions,
    "cores": int(cores),
}
print("COMSOLQ_RUNTIME", json.dumps(runtime), flush=True)

# Resolve the bootstrap's own modules before exposing staged imports.
sys.path.insert(0, os.getcwd())
sys.argv = [script]
try:
    runpy.run_path(script, run_name="__main__")
except SystemExit as error:
    if error.code is not None and error.code != 0:
        raise
except MemoryError:
    print("\nCOMSOLQ_MEMORY_ERROR", file=sys.stderr, flush=True)
    raise
except RuntimeError as error:
    # SciPy reports SuperLU allocation failures as RuntimeError, just like singular matrices.
    if str(error).startswith("SUPERLU_MALLOC fails "):
        print("\nCOMSOLQ_MEMORY_ERROR", file=sys.stderr, flush=True)
    raise

# A restarted worker may no longer be able to read the original exit status.
print("\nCOMSOLQ_COMPLETED", flush=True)
