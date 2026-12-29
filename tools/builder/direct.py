"""Record standalone checks. A workflow already owns its child processes."""

from contextlib import contextmanager
import os
from pathlib import Path
import sys
import unittest

from builder.queue_entry import execution, recorded_run, require_caller
from run_history import ID, PARENT, Run


ROOT = Path(__file__).resolve().parents[2]


@contextmanager
def standalone(stage, kind="test"):
    require_caller()
    if ID.fullmatch(os.environ.get(PARENT, "")):
        yield None
        return
    with recorded_run(Run, ROOT, "comsolrunner", execution=execution([], "direct"),
                      kind=kind, stage=stage, modules=[stage]) as history:
        print(f"Run ID: {history.run_id}", file=sys.stderr)
        yield history


def suite(stage, **options):
    # Start after unittest parses help and selectors, immediately before the actual run.
    class RecordedRunner(unittest.TextTestRunner):
        def run(self, tests):
            with standalone(stage) as history:
                result = super().run(tests)
                if history:
                    passed = result.wasSuccessful()
                    history.finish("passed" if passed else "failed", exitCode=int(not passed),
                                   results={"tests": result.testsRun, "skipped": len(result.skipped)})
                return result

    unittest.main(testRunner=RecordedRunner, **options)
