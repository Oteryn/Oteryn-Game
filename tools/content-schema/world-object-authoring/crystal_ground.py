"""Admit provisional placed ground where Crystal and the pinned client agree.

`--source` re-derives the reviewed sample from a pinned Crystal `data/items`
directory (zimbadev/crystalserver@201189f8); without it the Terrain shard and
placement keys are rebuilt from that committed sample.
"""

import argparse
import json
import sys
from functools import lru_cache
from pathlib import Path

from activity_static import compose_terrain_notes
from summer_ground import APPEARANCES_SHA256, ROOT, outputs_for, read_appearances

SAMPLE = Path(__file__).resolve().parent / "samples/crystal-ground-201189f8.json"
SHARD = "content/world/terrain/terrain-09000-09471.json"
COUNT = 472
MARKER_NOTE = (
    f" Additionally {COUNT} placed ground records where Crystal 201189f8 and the"
    " official client agree."
)


def derive(source):
    """Select placed provisional ground that Crystal and the official client agree on."""
    sys.path.insert(0, str(ROOT / "tools/content-schema/native-gameplay"))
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
            ROOT / f"content/assets/files/appearances-{APPEARANCES_SHA256}.dat"
        ).read_bytes()
    )
    index = json.loads((ROOT / "content/world/placements/index.json").read_bytes())
    # The scoped overlay owns these IDs and restricts their placements.
    scoped = {
        row["source_item_id"]
        for row in index["palette"]
        if row.get("scoped_spawn_ground")
    }
    previous = (
        set(json.loads(SAMPLE.read_bytes())["ground_speeds"])
        if SAMPLE.exists()
        else set()
    )
    existing = {
        record["identity"]["key"]
        for shard in (ROOT / "content/world/terrain").glob("terrain-*.json")
        if shard != ROOT / SHARD
        for record in json.loads(shard.read_bytes())["records"]
    }
    speeds, blocking = {}, []
    for row in index["palette"]:
        identifier = row["source_item_id"]
        if identifier in scoped:
            continue
        if not row["provisional"] and str(identifier) not in previous:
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
        if f"oteryn:terrain.tibia.i{identifier}" in existing:
            continue
        speeds[str(identifier)] = appearance.speed
        if "unpass" in appearance.flags:
            blocking.append(identifier)
    if len(speeds) != COUNT or "53066" not in speeds:
        raise ValueError(f"Crystal ground catalogue coverage changed: {len(speeds)}")
    return {
        "source": "zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8",
        "ground_speeds": dict(sorted(speeds.items(), key=lambda item: int(item[0]))),
        "blocking": sorted(blocking),
    }


def sample_bytes(document):
    return (json.dumps(document, indent=1, sort_keys=True) + "\n").encode()


@lru_cache(maxsize=2)
def outputs(root=ROOT):
    sample = json.loads(SAMPLE.read_bytes())
    speeds = {int(key): value for key, value in sample["ground_speeds"].items()}
    if len(speeds) != COUNT:
        raise ValueError("Crystal ground sample count changed")
    result = outputs_for(
        root, speeds, SHARD, MARKER_NOTE, frozenset(sample["blocking"])
    )
    marker_path = "content/world/terrain/index.json"
    marker = json.loads(result[marker_path])
    # The catalogue build publishes this note right after the Crystal spawn delta note.
    from crystal_delta_ground import MARKER_NOTE as DELTA_NOTE

    notes = marker["notes"].replace(MARKER_NOTE, "")
    if DELTA_NOTE not in notes:
        raise ValueError("Crystal spawn delta note is missing")
    marker["notes"] = compose_terrain_notes(
        notes.replace(DELTA_NOTE, DELTA_NOTE + MARKER_NOTE)
    )
    result[marker_path] = (
        json.dumps(marker, indent=2, ensure_ascii=False) + "\n"
    ).encode()
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source", type=Path, help="pinned Crystal data/items directory"
    )
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    files = {}
    if args.source:
        files[str(SAMPLE.relative_to(ROOT))] = sample_bytes(derive(args.source))
    if not args.source or not args.check:
        if args.source and not args.check:
            SAMPLE.write_bytes(files[str(SAMPLE.relative_to(ROOT))])
        files.update(outputs())
    if args.check:
        from world_objects import validate_record

        for record in json.loads(files.get(SHARD, outputs()[SHARD]))["records"]:
            if errors := validate_record(record):
                raise SystemExit(
                    f"invalid Crystal ground {record['identity']}: {errors}"
                )
    for path, raw in files.items():
        target = ROOT / path
        if args.check:
            if target.read_bytes() != raw:
                raise SystemExit(f"stale Crystal ground: {path}")
        else:
            target.write_bytes(raw)
