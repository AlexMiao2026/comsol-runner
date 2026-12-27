"""Run changed checks, --rules for static rules or --full for host regression."""

import sys

from builder.test import cli


def main():
    return cli(["run", *sys.argv[1:]])


if __name__ == "__main__":
    sys.exit(main())
