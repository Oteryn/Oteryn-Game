#!/usr/bin/env python3
"""Compare the test names of one PostgreSQL shard before and after a change of its test crate.

Input: two files with the output of a test binary run with `--list`. Exit 1 when a test is lost,
new or listed a different number of times.
"""

from __future__ import annotations

import argparse
import sys
from collections import Counter
from pathlib import Path

SUFFIX = ": test"


def test_names(text: str) -> Counter[str]:
    return Counter(
        line.removesuffix(SUFFIX) for line in text.splitlines() if line.endswith(SUFFIX)
    )


def compare(old: Counter[str], new: Counter[str]) -> list[str]:
    problems = [f"{side} list has no test" for side, names in (("old", old), ("new", new)) if not names]
    for name in sorted(old.keys() | new.keys()):
        before, after = old[name], new[name]
        if after == 0:
            problems.append(f"lost: {name}")
        elif before == 0:
            problems.append(f"new: {name}")
        elif before != after:
            problems.append(f"listed {before} times, now {after}: {name}")
        elif after > 1:
            problems.append(f"doubled in both lists: {name}")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old", type=Path)
    parser.add_argument("new", type=Path)
    arguments = parser.parse_args()
    old, new = (
        test_names(path.read_text(encoding="utf-8")) for path in (arguments.old, arguments.new)
    )
    problems = compare(old, new)
    for problem in problems:
        print(problem)
    print(f"old {old.total()} tests, new {new.total()} tests, {len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
