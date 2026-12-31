# SPDX-License-Identifier: MIT-0
"""Prints how many rows a CSV file has and what its columns hold."""

import csv
import sys


def number(cell):
    try:
        return float(cell)
    except ValueError:
        return None


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    try:
        with open(sys.argv[1], newline="", encoding="utf-8-sig") as file:
            rows = list(csv.reader(file))
    except (OSError, UnicodeDecodeError, csv.Error) as error:
        # Anything but exit code 0 is an error for the agent.
        sys.exit(f"cannot read {sys.argv[1]}: {error}")
    if not rows:
        print("The file is empty.")
        return
    names, rows = rows[0], rows[1:]
    print(f"{len(rows)} rows, {len(names)} columns")
    for index, name in enumerate(names):
        cells = [row[index] if index < len(row) else "" for row in rows]
        numbers = [n for n in map(number, cells) if n is not None]
        line = f"- {name}: {cells.count('')} empty"
        if numbers:
            line += f", from {min(numbers):.12g} to {max(numbers):.12g}"
        print(line)


main()
