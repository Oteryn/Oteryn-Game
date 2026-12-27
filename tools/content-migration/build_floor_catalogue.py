#!/usr/bin/env python3
"""Project native floor masks from the WorldObject and Terrain catalogues."""

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-object-authoring"))

from activity_static import official_appearances
from crystal_traversal_facts import ITEM_FLOOR_CHANGES, WALKABLE_ITEM_FIXTURES

BITS = {
    "down": 1,
    "north": 2,
    "south": 4,
    "east": 8,
    "west": 16,
    "southalt": 32,
    "eastalt": 64,
}


def render(root: Path) -> str:
    tables = {}
    for directory, stem in [
        ("objects", "objects"),
        ("terrain", "terrain"),
    ]:
        masks = {}
        for shard in (root / "content/world" / directory).glob(f"{stem}-*.json"):
            for record in json.loads(shard.read_bytes())["records"]:
                identifier = int(record["identity"]["key"].rsplit(".i", 1)[1])
                fact = record["floor_change"]
                if fact["state"] != "KNOWN":
                    continue
                if identifier in masks:
                    raise ValueError(f"{directory}: duplicate floor change {identifier}")
                masks[identifier] = BITS[fact["value"]]
        tables[directory] = [json.dumps(row) for row in sorted(masks.items())]
    appearances, members = official_appearances(root)
    fixture_ids = set(ITEM_FLOOR_CHANGES) | set(WALKABLE_ITEM_FIXTURES)
    for identifier in fixture_ids:
        flags = appearances[identifier]["flags"]
        if identifier not in members or not flags.get("flags.unmove") or flags.get("flags.unpass"):
            raise ValueError(f"Item {identifier} is not a fixed walkable fixture")
    tables["items"] = [
        json.dumps([identifier, BITS[direction]])
        for identifier, direction in sorted(ITEM_FLOOR_CHANGES.items())
    ]
    tables["walkable_traversal_fixtures"] = [", ".join(map(str, WALKABLE_ITEM_FIXTURES))]
    body = ",\n".join(
        f"  {json.dumps(name)}: [\n" + ",\n".join(f"    {row}" for row in rows) + "\n  ]"
        for name, rows in tables.items()
    )
    return (
        '{\n  "schema": "OTERYN_FLOOR_CHANGES/v1",\n'
        '  "generated_by": "tools/content-migration/build_floor_catalogue.py",\n'
        f"{body}\n}}\n"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = ROOT / "rulesets/movement/floor-changes.json"
    expected = render(ROOT)
    if args.check:
        if output.read_text() != expected:
            raise SystemExit("floor catalogue is stale")
    elif not output.is_file() or output.read_text() != expected:
        output.write_text(expected)
