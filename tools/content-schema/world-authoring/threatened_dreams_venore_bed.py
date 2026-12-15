"""Restore Allen's son's two-tile bed from the pinned Crystal source map."""

import argparse
import hashlib
import json
from pathlib import Path

import world_region_codec as codec
from quest_chest_bindings import INDEX, SUMMARY, canonical

ROOT = Path(__file__).resolve().parents[3]
REGION = "content/world/placements/region-z05-x128-y125.b3"
SOURCE = "threatened_dreams_venore_bed"
SOURCE_MAP = (
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/world/world.otbm"
)
SOURCE_SHA256 = "c0549a4c94e1706861252a6cd7db7a3545cdd2f96259f405c5481e45d02a3f85"
BEFORE = {
    (33001, 32060): [(17518, 0, None), (17533, 0, None), (2524, 0, {"count": 5})],
    (33001, 32061): [(17516, 0, None)],
}
AFTER = {
    (33001, 32060): [(17518, 0, None), (17533, 0, None), (2487, 0, None)],
    (33001, 32061): [(17516, 0, None), (2488, 0, None)],
}
EVIDENCE = {
    "basis": "CRYSTAL_DONOR_MAP",
    "source": SOURCE_MAP,
    "sha256": SOURCE_SHA256,
    "cells": [[x, y, 5] for x, y in sorted(AFTER)],
    "items_added": 1,
}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def overlay_outputs(outputs):
    index = json.loads(outputs[INDEX])
    summary = json.loads(outputs[SUMMARY])
    previous = index["source"].get(SOURCE)
    if index["source"] != summary["source"] or previous not in (None, EVIDENCE):
        raise ValueError("Venore bed provenance differs")
    raw = outputs[REGION]
    (row,) = [row for row in index["regions"] if row["path"] == REGION]
    if row["sha256"] != digest(raw):
        raise ValueError("Venore bed region digest differs")
    z, rx, ry, regions = codec.decode_region(raw)
    if (z, rx, ry) != (5, 128, 125):
        raise ValueError("Venore bed region coordinates differ")

    palette = index["palette"]
    admitted = {}
    for item in (2487, 2488):
        (slot,) = [
            i
            for i, entry in enumerate(palette)
            if entry["source_item_id"] == item
            and entry["key"] == f"oteryn:item.tibia.i{item}"
            and not entry["provisional"]
        ]
        admitted[item] = slot
    expected = (BEFORE if previous is None else AFTER).copy()
    encoded = {}
    for local, tiles in regions:
        for i, (x, y, flags, house, zones, items) in enumerate(tiles):
            at = (x, y)
            if at not in expected:
                continue
            stack = [
                (palette[slot]["source_item_id"], depth, attrs)
                for slot, depth, attrs in items
            ]
            if flags or house or zones or stack != expected.pop(at):
                raise ValueError(f"Venore bed source stack differs at {at}")
            if previous is None:
                new = AFTER[at][-1][0]
                untouched = items[:-1] if at == (33001, 32060) else items
                tiles[i] = (
                    x,
                    y,
                    flags,
                    house,
                    zones,
                    [*untouched, (admitted[new], 0, None)],
                )
        if previous is None:
            sx, sy = codec.sector_key(*tiles[0][:2])
            encoded[local] = codec.encode_sector_tiles(sx, sy, tiles)
    if expected:
        raise ValueError(f"Venore bed source cells are missing: {sorted(expected)}")
    if previous is not None:
        return

    amended = codec.encode_region(z, rx, ry, encoded)
    row["sha256"] = digest(amended)
    row["items"] += 1
    index["totals"]["items"] += 1
    index["source"][SOURCE] = EVIDENCE
    summary["source"] = index["source"]
    summary["totals"] = index["totals"]
    summary["bytes_on_disk"] += len(amended) - len(raw)
    summary["palette"]["families"]["item"]["occurrences"] += 1
    summary["item_attributes"]["count"] -= 1
    outputs.update(
        {REGION: amended, INDEX: canonical(index), SUMMARY: canonical(summary)}
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    original = {
        path: (args.root / path).read_bytes() for path in (INDEX, SUMMARY, REGION)
    }
    outputs = original.copy()
    overlay_outputs(outputs)
    for path, raw in outputs.items():
        if original[path] == raw:
            continue
        if args.check:
            raise SystemExit("Venore bed donor correction is missing")
        (args.root / path).write_bytes(raw)
