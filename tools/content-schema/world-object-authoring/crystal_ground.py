"""Admit provisional ground where Crystal and the pinned client agree."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

from summer_ground import APPEARANCES_SHA256, ROOT, ground_record, read_appearances

sys.path.insert(0, str(ROOT / "tools/content-schema/native-gameplay"))
from build_crystal_item_collision import load_source
from build_source_world import fields, policies

SHARD = ROOT / "content/world/terrain/terrain-09000-09492.json"
PLACEMENTS = ROOT / "content/world/placements/index.json"
# The specialized Blood Vestibule and summer ground shards own these records.
SPECIALIZED = {
    40198, 40232, 45317, 45470, 45471, 45472, 45473, 45474, 45475, 45476,
    48568, 48569, 48570, 48571, 48572, 48573,
}


def regenerate(source, check):
    appearance_bytes = load_source(source, "appearances.dat")
    xml = load_source(source, "items.xml")
    identifiers = {fields(record)[1][0] for record in fields(appearance_bytes)[1]}
    donor = {
        item["server_item_id"]: item
        for item in policies(appearance_bytes, xml, identifiers)
    }
    artifact = f"content/assets/files/appearances-{APPEARANCES_SHA256}.dat"
    official_bytes = (ROOT / artifact).read_bytes()
    if hashlib.sha256(official_bytes).hexdigest() != APPEARANCES_SHA256:
        raise ValueError("official appearances digest")
    official = read_appearances(official_bytes)
    previous = {
        record["provenance"]["source_item_id"]
        for record in json.loads(SHARD.read_bytes())["records"]
    } if SHARD.exists() else set()
    previous.update(SPECIALIZED)
    index = json.loads(PLACEMENTS.read_bytes())
    # The scoped overlay owns these IDs and restricts their placements.
    scoped = {
        row["source_item_id"] for row in index["palette"] if row.get("scoped_spawn_ground")
    }
    existing = {
        record["identity"]["key"]: record
        for shard in SHARD.parent.glob("terrain-*.json")
        if shard != SHARD
        for record in json.loads(shard.read_bytes())["records"]
    }
    records = []
    specialized = set()
    for row in index["palette"]:
        identifier = row["source_item_id"]
        if identifier in scoped:
            continue
        if not row["provisional"] and identifier not in previous:
            continue
        source_item = donor.get(identifier)
        appearance = official.get(identifier)
        if (
            source_item is None or appearance is None
            or not source_item["ground"] or source_item["floor_change"]
            or "bank" not in appearance.flags or not 0 < appearance.speed <= 1000
            or source_item["ground_speed"] != appearance.speed
            or source_item["block_solid"] != ("unpass" in appearance.flags)
        ):
            continue
        record = ground_record(ROOT, artifact, appearance, identifier)
        row.update(key=record["identity"]["key"], provisional=False)
        if identifier in SPECIALIZED:
            if existing.get(record["identity"]["key"]) != record:
                raise ValueError(f"Specialized Crystal ground record differs: {identifier}")
            specialized.add(identifier)
        elif record["identity"]["key"] not in existing:
            records.append(record)
    if specialized != SPECIALIZED:
        raise ValueError(f"Missing specialized Crystal ground: {SPECIALIZED - specialized}")
    coverage = len(records) + len(specialized)
    if coverage != 493 or not any(r["provenance"]["source_item_id"] == 53066 for r in records):
        raise ValueError(f"Crystal ground catalogue coverage changed: {coverage}")
    for path, document in (
        (SHARD, {"family": "Terrain", "records": records}),
        (PLACEMENTS, index),
    ):
        raw = (json.dumps(document, sort_keys=True, separators=(",", ":"), ensure_ascii=False) + "\n").encode()
        if check:
            if path.read_bytes() != raw:
                raise ValueError(f"stale Crystal ground: {path}")
        else:
            path.write_bytes(raw)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="pinned Crystal data/items directory")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    regenerate(args.source, args.check)
