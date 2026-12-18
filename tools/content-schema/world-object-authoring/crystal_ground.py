"""Admit provisional ground where pinned Crystal 201189f8 and the pinned client agree.

`--source DIR` re-derives the reviewed selection from the pinned Crystal `data/items`
directory (`appearances.dat` and `items.xml`, digests checked) and rewrites the committed
sample; without it the committed sample drives the Terrain shard and palette routes.
"""

import argparse
import json
import sys
from pathlib import Path

from summer_ground import APPEARANCES_SHA256, ROOT, ground_records

SAMPLE = (
    ROOT
    / "tools/content-schema/world-object-authoring/samples/crystal-ground-201189f8.json"
)
SHARD = "content/world/terrain/terrain-09000-09471.json"
PLACEMENTS = "content/world/placements/index.json"
COUNT = 472


def select(source, root=ROOT):
    """Provisional palette grounds whose Crystal and client facts agree."""
    from client_appearance_reader import read_appearances

    sys.path.insert(0, str(root / "tools/content-schema/native-gameplay"))
    from build_crystal_item_collision import load_source
    from build_source_world import fields, policies

    appearance_bytes = load_source(source, "appearances.dat")
    xml = load_source(source, "items.xml")
    identifiers = {fields(record)[1][0] for record in fields(appearance_bytes)[1]}
    donor = {
        item["server_item_id"]: item
        for item in policies(appearance_bytes, xml, identifiers)
    }
    official = read_appearances(
        (
            root / f"content/assets/files/appearances-{APPEARANCES_SHA256}.dat"
        ).read_bytes()
    )
    index = json.loads((root / PLACEMENTS).read_bytes())
    previous = (
        set(map(int, json.loads(SAMPLE.read_bytes())["ground_speeds"]))
        if SAMPLE.exists()
        else set()
    )
    # The scoped overlay owns these IDs and restricts their placements.
    scoped = {
        row["source_item_id"]
        for row in index["palette"]
        if row.get("scoped_spawn_ground")
    }
    selected = {}
    for row in index["palette"]:
        identifier = row["source_item_id"]
        if identifier in scoped:
            continue
        if not row["provisional"] and identifier not in previous:
            continue
        source_item = donor.get(identifier)
        appearance = official.get(identifier)
        if (
            source_item is None
            or appearance is None
            or not source_item["ground"]
            or source_item["floor_change"]
            or "bank" not in appearance.flags
            or not 0 < appearance.speed <= 1000
            or source_item["ground_speed"] != appearance.speed
            or source_item["block_solid"] != ("unpass" in appearance.flags)
        ):
            continue
        selected[identifier] = appearance.speed
    if len(selected) != COUNT or 53066 not in selected:
        raise ValueError(f"Crystal ground catalogue coverage changed: {len(selected)}")
    return selected


def outputs(sample=None, root=ROOT):
    sample = json.loads(SAMPLE.read_bytes() if sample is None else sample)
    ground_speeds = {int(key): value for key, value in sample["ground_speeds"].items()}
    if len(ground_speeds) != COUNT:
        raise ValueError("Crystal ground sample size changed")
    records = ground_records(ground_speeds, root, blocking=True)
    if any(
        row["ground_speed"]["value"]
        != ground_speeds[row["provenance"]["source_item_id"]]
        for row in records
    ):
        raise ValueError("Crystal ground speed differs from the official appearance")
    index = json.loads((root / PLACEMENTS).read_bytes())
    for record in records:
        item = record["provenance"]["source_item_id"]
        selected = [row for row in index["palette"] if row["source_item_id"] == item]
        if len(selected) != 1:
            raise ValueError(f"ground {item} must have one stable palette position")
        selected[0].update(key=record["identity"]["key"], provisional=False)
    encode = lambda value: (
        json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
        + "\n"
    ).encode()
    return {
        SHARD: encode({"family": "Terrain", "records": records}),
        PLACEMENTS: encode(index),
    }


def sample_bytes(selected):
    return (
        json.dumps(
            {
                "source": {
                    "repository": "zimbadev/crystalserver",
                    "revision": "201189f871d23597b82caf88fd611454a2ddefb8",
                    "official_appearances_sha256": APPEARANCES_SHA256,
                },
                "ground_speeds": {str(key): selected[key] for key in sorted(selected)},
            },
            indent=2,
        )
        + "\n"
    ).encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--source", type=Path, help="pinned Crystal data/items directory"
    )
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    sample = (
        SAMPLE.read_bytes()
        if args.source is None
        else sample_bytes(select(args.source))
    )
    files = {SAMPLE.relative_to(ROOT).as_posix(): sample, **outputs(sample)}
    for path, raw in files.items():
        target = ROOT / path
        if args.check:
            if not target.exists() or target.read_bytes() != raw:
                raise SystemExit(f"stale Crystal ground: {path}")
        else:
            target.write_bytes(raw)


if __name__ == "__main__":
    main()
