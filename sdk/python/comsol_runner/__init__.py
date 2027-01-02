"""Submit Python jobs and follow their results through comsolq."""

from .client import Runner
from .transport import RunnerError

__all__ = ["Runner", "RunnerError"]
