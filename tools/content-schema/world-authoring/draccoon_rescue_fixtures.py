"""Add the Draccoon's equipment at the existing chamber and catapult island."""

import argparse
import hashlib
import json
from collections import Counter
from pathlib import Path

import world_region_codec as codec
from quest_chest_bindings import INDEX, SUMMARY, canonical

ROOT = Path(__file__).resolve().parents[3]
SOURCE = "draccoon_rescue_fixtures"
EQUIPMENT = {
    "content/world/placements/region-z06-x126-y123.b3": {
        (32355, 31599): (4515, 44563),
    },
    "content/world/placements/region-z15-x130-y122.b3": {
        (33391, 31452): (416, 2963),
        (33392, 31452): (416, 3134),
        (33393, 31452): (416, 2471),
    },
}
EVIDENCE = {
    "basis": "CHOSEN_OTERYN_APPROXIMATION",
    "quest": "oteryn:quest.authored.20_years_a_cook_quest",
    "source": "https://www.tibiawiki.com.br/index.php?curid=61193&oldid=445567",
    "items_added": sum(map(len, EQUIPMENT.values())),
    "original_regions": sorted(EQUIPMENT),
}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def overlay_outputs(outputs):
    index = json.loads(outputs[INDEX])
    summary = json.loads(outputs[SUMMARY])
    if index["source"] != summary["source"] or index["source"].get(SOURCE) not in (
        None,
        EVIDENCE,
    ):
        raise ValueError("Draccoon fixture provenance differs")
    installed = SOURCE in index["source"]
    palette = index["palette"]
    rows = {row["path"]: row for row in index["regions"]}
    additions = Counter()
    for path, fixtures in EQUIPMENT.items():
        before = outputs[path]
        row = rows[path]
        if row["sha256"] != digest(before):
            raise ValueError(f"Draccoon region digest differs: {path}")
        floor, rx, ry, decoded = codec.decode_region(before)
        encoded = {}
        unseen = set(fixtures)
        for local, tiles in decoded:
            for i, (x, y, flags, house, zones, stack) in enumerate(tiles):
                if (x, y) not in fixtures:
                    continue
                unseen.remove((x, y))
                ground, fixture = fixtures[(x, y)]
                expected = (ground, fixture) if installed else (ground,)
                found = [
                    (palette[slot]["source_item_id"], depth, attrs)
                    for slot, depth, attrs in stack
                ]
                if (
                    flags
                    or house
                    or zones
                    or found != [(item, 0, None) for item in expected]
                ):
                    raise ValueError(
                        f"Draccoon fixture source stack differs: {(x, y, floor)}"
                    )
                if not installed:
                    (slot,) = [
                        slot
                        for slot, value in enumerate(palette)
                        if value["source_item_id"] == fixture
                        and not value["provisional"]
                    ]
                    family = (
                        "world_object"
                        if palette[slot]["key"].startswith("oteryn:world-object.")
                        else "item"
                    )
                    additions[family] += 1
                    tiles[i] = (x, y, flags, house, zones, [*stack, (slot, 0, None)])
            if not installed:
                encoded[local] = codec.encode_sector_tiles(
                    *codec.sector_key(*tiles[0][:2]), tiles
                )
        if unseen:
            raise ValueError(
                f"Draccoon fixture source cells are absent: {sorted(unseen)}"
            )
        if not installed:
            raw = codec.encode_region(floor, rx, ry, encoded)
            row.update(sha256=digest(raw), items=row["items"] + len(fixtures))
            summary["bytes_on_disk"] += len(raw) - len(before)
            outputs[path] = raw
    if not installed:
        index["totals"]["items"] += EVIDENCE["items_added"]
        for family, count in additions.items():
            summary["palette"]["families"][family]["occurrences"] += count
        index["source"][SOURCE] = EVIDENCE
        summary["source"] = index["source"]
        summary["totals"] = index["totals"]
        outputs[INDEX] = canonical(index)
        outputs[SUMMARY] = canonical(summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    original = {
        path: (args.root / path).read_bytes() for path in (INDEX, SUMMARY, *EQUIPMENT)
    }
    outputs = original.copy()
    overlay_outputs(outputs)
    for path, raw in outputs.items():
        if raw == original[path]:
            continue
        if args.check:
            raise SystemExit(f"Draccoon fixture output differs: {path}")
        (args.root / path).write_bytes(raw)
