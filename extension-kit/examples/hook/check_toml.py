# SPDX-License-Identifier: MIT-0
"""Prints what is wrong with a TOML file, and nothing when it is valid."""

import sys
import tomllib


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    path = sys.argv[1]
    try:
        with open(path, "rb") as file:
            tomllib.load(file)
    except (tomllib.TOMLDecodeError, UnicodeDecodeError) as error:
        # The agent reads this.
        print(f"{path} is not valid TOML: {error}")


main()
