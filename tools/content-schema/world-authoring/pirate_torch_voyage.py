"""Publish the authored Torch vessel and Smaralda's crystal ball."""

import argparse
import hashlib
import json
from collections import defaultdict
from pathlib import Path

import world_region_codec as codec
from quest_chest_bindings import INDEX, SUMMARY, canonical

ROOT = Path(__file__).resolve().parents[3]
SHORE = "content/world/placements/region-z07-x125-y126.b3"
QUEST_FILE = "content/quests/definitions/quests-00200-00299.json"
QUEST = "oteryn:quest.authored.a_pirate_s_death_to_me"
SOURCE = "pirate_torch_voyage"
BALL = (32230, 32295)
GROUND = 408
RAIL = 4917
PORTAL = 37000
CRATE = 2471
TABLE = 2319
CRYSTAL_BALL = 3076
DECKS = {
    14: {(20737, 20741): (PORTAL,), (20749, 20741): (PORTAL,)},
    15: {(20745, 20739): (CRATE,), (20749, 20741): (PORTAL,)},
}
REGIONS = {z: "content/world/placements/" + codec.region_name(z, 81, 81) for z in DECKS}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def patch_shore(raw, palette, slots, installed):
    floor, rx, ry, decoded = codec.decode_region(raw)
    expected = [4515, TABLE, CRYSTAL_BALL] if installed else [4515]
    encoded = {}
    for local, tiles in decoded:
        for i, (x, y, flags, house, zones, items) in enumerate(tiles):
            if (x, y) != BALL:
                continue
            stack = [
                (palette[slot]["source_item_id"], depth, attrs)
                for slot, depth, attrs in items
            ]
            if (
                flags
                or house
                or zones
                or stack != [(item, 0, None) for item in expected]
            ):
                raise ValueError("Smaralda's crystal ball shore stack differs")
            if not installed:
                fixtures = [(slots[item], 0, None) for item in (TABLE, CRYSTAL_BALL)]
                tiles[i] = (x, y, flags, house, zones, [*items, *fixtures])
            expected = None
        if not installed:
            encoded[local] = codec.encode_sector_tiles(
                *codec.sector_key(*tiles[0][:2]), tiles
            )
    if expected is not None:
        raise ValueError("Smaralda's crystal ball shore cell is missing")
    return raw if installed else codec.encode_region(floor, rx, ry, encoded)


def deck(floor, fixtures, slots):
    sectors = defaultdict(list)
    for y in range(20737, 20746):
        for x in range(20736, 20751):
            edge = x in (20736, 20750) or y in (20737, 20745)
            stack = (GROUND, *fixtures.get((x, y), (RAIL,) if edge else ()))
            sector = codec.sector_key(x, y)
            sectors[sector].append(
                (x, y, 0, 0, (), [(slots[item], 0, None) for item in stack])
            )
    raw = codec.encode_region(
        floor,
        81,
        81,
        {
            (sy % 8) * 8 + sx % 8: codec.encode_sector_tiles(sx, sy, tiles)
            for (sx, sy), tiles in sectors.items()
        },
    )
    tiles = sum(map(len, sectors.values()))
    items = sum(len(tile[-1]) for tiles in sectors.values() for tile in tiles)
    return raw, tiles, items, len(sectors)


def overlay_outputs(outputs, root):
    index = json.loads(outputs[INDEX])
    summary = json.loads(outputs[SUMMARY])
    if index["source"] != summary["source"]:
        raise ValueError("Torch placement provenance differs")
    previous = index["source"].get(SOURCE)
    installed = previous is not None
    palette = index["palette"]
    slots = {}
    for item in (GROUND, RAIL, PORTAL, CRATE, TABLE, CRYSTAL_BALL):
        (slots[item],) = (
            i
            for i, entry in enumerate(palette)
            if entry["source_item_id"] == item
            and entry["key"] == f"oteryn:item.tibia.i{item}"
            and not entry["provisional"]
        )
    rows = {row["path"]: row for row in index["regions"]}
    before = outputs[SHORE]
    if rows[SHORE]["sha256"] != digest(before):
        raise ValueError("Torch shore region digest differs")
    shore = patch_shore(before, palette, slots, installed)
    metadata = {}
    generated = {SHORE: shore}
    tiles_added = 0
    items_added = 2
    sectors_added = 0
    for floor, fixtures in DECKS.items():
        path = REGIONS[floor]
        raw, tiles, items, sectors = deck(floor, fixtures, slots)
        row = {"path": path, "sha256": digest(raw), "tiles": tiles, "items": items}
        if installed:
            if rows.get(path) != row or outputs.get(path) != raw:
                raise ValueError(f"Torch deck differs: {path}")
        elif path in rows or path in outputs:
            raise ValueError(f"Torch deck region is occupied: {path}")
        generated[path] = raw
        rows[path] = row
        metadata[str(floor)] = {"tiles": tiles, "items": items, "sectors": sectors}
        tiles_added += tiles
        items_added += items
        sectors_added += sectors

    entries = json.loads((root / QUEST_FILE).read_bytes())["records"]
    (recipe,) = [
        row["definition"]["recipe"]
        for row in entries
        if row["definition"]["identity"]["key"] == QUEST
    ]
    recipe_bytes = json.dumps(
        recipe, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    ).encode()
    evidence = {
        "basis": "CHOSEN_OTERYN_APPROXIMATION",
        "source_equivalence": False,
        "quest": QUEST,
        "recipe_sha256": digest(recipe_bytes),
        "source": "https://www.tibiawiki.com.br/index.php?curid=2578&oldid=443762",
        "shore": SHORE,
        "decks": metadata,
        "items_added": items_added,
        "tiles_added": tiles_added,
        "raw_teleports_added": 0,
    }
    if installed:
        if previous != evidence:
            raise ValueError("Torch deck provenance differs")
        return

    rows[SHORE].update(sha256=digest(shore), items=rows[SHORE]["items"] + 2)
    index["regions"] = [rows[path] for path in sorted(rows)]
    index["shards"] = sorted(rows)
    index["totals"]["regions"] += len(DECKS)
    index["totals"]["tiles"] += tiles_added
    index["totals"]["items"] += items_added
    index["totals"]["sectors"] += sectors_added
    index["source"][SOURCE] = evidence
    for floor, counts in metadata.items():
        summary["tiles_by_floor"][floor] += counts["tiles"]
    summary["source"] = index["source"]
    summary["totals"] = index["totals"]
    summary["bytes_on_disk"] += sum(map(len, generated.values())) - len(before)
    summary["palette"]["families"]["item"]["occurrences"] += items_added
    outputs.update(generated)
    outputs[INDEX] = canonical(index)
    outputs[SUMMARY] = canonical(summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    original = {
        path: (args.root / path).read_bytes()
        for path in (INDEX, SUMMARY, SHORE, *REGIONS.values())
        if (args.root / path).exists()
    }
    outputs = original.copy()
    overlay_outputs(outputs, args.root)
    for path, raw in outputs.items():
        if original.get(path) == raw:
            continue
        if args.check:
            raise SystemExit(f"Torch vessel output differs: {path}")
        (args.root / path).write_bytes(raw)
