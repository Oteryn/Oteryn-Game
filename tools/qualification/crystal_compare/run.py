#!/usr/bin/env python3
"""Compare our content with a Crystal checkout and write every difference as one tsv line.

    python3 -I tools/qualification/crystal_compare/run.py --crystal <checkout> --out <folder> [area ...]

One `<area>.tsv` per area and `summary.tsv` (area, kind, field, class, rows) go to the output folder,
which must lie outside both trees: the rows quote Crystal values. Nothing is written anywhere else.
"""
import argparse
import collections
import importlib
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402

AREAS = ("monsters", "npcs", "spells", "items", "consistency")
ENDS = "minimum|maximum|interval|chance|range|area|effect|missile|duration|speed|condition|total|tick|element|target|count"


def group(row):
    """The field without the part that names one attack, item or line, for counting."""
    field = str(row.field)
    if row.kind in ("talk", "travel", "offer"):  # "keyword job", "route zao", "sells parcel (3503)"
        named = re.match(r"(keyword|script word|route|sells|buys|teaches) ", field)
        if named:
            return named[1]
    if row.kind in ("attack", "defence spell", "loot") or field.startswith("loot "):
        match = re.search(rf" ({ENDS})$", field)
        if match:
            return match[1]
        if field.startswith("loot "):
            return "entry"
    return field


def summary(area, rows):
    return collections.Counter((area, row.kind, group(row), row.grade) for row in rows)


def main(arguments=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--crystal", type=Path, required=True, help="the Crystal checkout; it is only read")
    parser.add_argument("--out", type=Path, required=True, help="output folder outside both trees")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3], help="our repository")
    parser.add_argument("areas", nargs="*", metavar="area", help=f"default: all of {', '.join(AREAS)}")
    options = parser.parse_args(arguments)
    unknown = set(options.areas) - set(AREAS)
    if unknown:
        parser.error(f"unknown area: {', '.join(sorted(unknown))}")
    root, crystal, out = options.root.resolve(), options.crystal.resolve(), options.out.resolve()
    if not (crystal / "data/items/items.xml").is_file():
        parser.error(f"{crystal} is not a Crystal checkout")
    if any(out == tree or tree in out.parents for tree in (root, crystal)):
        parser.error("the output folder must lie outside the repository and the Crystal checkout")
    out.mkdir(parents=True, exist_ok=True)
    items = common.Items(crystal / "data/items/items.xml")
    counts = collections.Counter()
    for area in options.areas or AREAS:
        start = time.monotonic()
        report = importlib.import_module(area).compare(root, crystal, items)
        common.write(out / f"{area}.tsv", report.rows)
        counts += summary(area, report.rows)
        grades = collections.Counter(row.grade for row in report.rows)
        print(f"{area}: {len(report.rows)} differences in {sum(report.compared.values())} comparisons, "
              f"gap {grades['gap']}, unclear {grades['unclear']}, deliberate {grades['deliberate']} ({time.monotonic() - start:.0f} s)", flush=True)
    with (out / "summary.tsv").open("w", encoding="utf-8") as table:
        table.write("area\tkind\tfield\tclass\trows\n")
        for (area, kind, field, grade), number in sorted(counts.items(), key=lambda entry: (entry[0][0], -entry[1], entry[0])):
            table.write("\t".join((area, kind, field, grade, str(number))) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
