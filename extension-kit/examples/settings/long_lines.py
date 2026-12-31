# SPDX-License-Identifier: MIT-0
"""Lists the lines of a file that are longer than --max."""

import argparse
import sys


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--max", type=int, required=True)
    parser.add_argument("path")
    given = parser.parse_args()
    try:
        with open(given.path, encoding="utf-8") as file:
            lines = file.read().splitlines()
    except (OSError, UnicodeDecodeError) as error:
        # Anything but exit code 0 is an error for the agent.
        sys.exit(f"cannot read {given.path}: {error}")
    long = [(n, len(line)) for n, line in enumerate(lines, 1) if len(line) > given.max]
    for number, length in long:
        print(f"line {number}: {length} characters")
    if not long:
        print(f"No line is longer than {given.max} characters.")


main()
