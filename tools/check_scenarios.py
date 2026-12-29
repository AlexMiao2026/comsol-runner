"""Preview or run the scenario suite."""

import subprocess
import sys

from builder.checks import shell_code
from builder.lab import main


def cli():
    try:
        main()
    except subprocess.CalledProcessError as error:
        print(f"Scenario command exited with {error.returncode}", file=sys.stderr)
        return shell_code(error.returncode)
    except KeyboardInterrupt:
        return 130
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(cli())
