"""Admit provisional ground where Crystal and the pinned client agree."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

from summer_ground import APPEARANCES_SHA256, ROOT, ground_records, read_appearances

sys.path.insert(0, str(ROOT / "tools/content-schema/native-gameplay"))
from build_source_world import fields, policies

SHARD = ROOT / "content/world/terrain/terrain-09000-09476.json"
PLACEMENTS = ROOT / "content/world/placements/index.json"
DONOR_DIGESTS = {
    "appearances.dat": "17a72b30b5c3c9ca8c1283cfb2febd2a93a145ff8ab66916f7a412d0f1dee5a1",
    "items.xml": "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509",
}


def load_source(source, name):
    raw = (source / name).read_bytes()
    if hashlib.sha256(raw).hexdigest() != DONOR_DIGESTS[name]:
        raise ValueError(f"Crystal source digest: {name}")
    return raw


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
    index = json.loads(PLACEMENTS.read_bytes())
    # The scoped overlay owns these IDs and restricts their placements.
    scoped = {
        row["source_item_id"] for row in index["palette"] if row.get("scoped_spawn_ground")
    }
    existing = {
        record["identity"]["key"]
        for shard in SHARD.parent.glob("terrain-*.json")
        if shard != SHARD
        for record in json.loads(shard.read_bytes())["records"]
    }
    covered = []
    retained = []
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
        key = f"oteryn:terrain.tibia.i{identifier}"
        row.update(key=key, provisional=False)
        covered.append(identifier)
        if key not in existing:
            retained.append(identifier)
    records = ground_records(retained, allow_blocking=True)
    if len(covered) != 477 or 53066 not in covered:
        raise ValueError(f"Crystal ground catalogue coverage changed: {len(covered)}")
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
