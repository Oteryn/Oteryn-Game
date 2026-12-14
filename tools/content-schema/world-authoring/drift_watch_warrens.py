"""Publish the original Drift Watch Warrens into vacant Northern Drifts tiles."""

import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

import world_region_codec as codec

ROOT = Path(__file__).resolve().parents[3]
PLACEMENTS = "content/world/placements"
INDEX = f"{PLACEMENTS}/index.json"
SUMMARY = "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
DESCRIPTOR = "tools/content-schema/world-authoring/samples/drift-watch-warrens.json"
SOURCE = "drift_watch_warrens"


def canonical(document):
    return (json.dumps(document, sort_keys=True, separators=(",", ":")) + "\n").encode()


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def region_path(at):
    x, y, z = at
    return f"{PLACEMENTS}/{codec.region_name(z, x // 256, y // 256)}"


def in_warrens(at):
    x, y, z = at
    return z in (8, 9) and 32512 <= x <= 32528 and 31019 <= y <= 31035


def layout(document):
    """Expand inclusive room rectangles and place a closed wall around their union."""
    floors = {
        (x, y, int(z))
        for z, rooms in document["rooms"].items()
        for left, top, right, bottom in rooms
        for y in range(top, bottom + 1)
        for x in range(left, right + 1)
    }
    walls = {
        (x + dx, y + dy, z)
        for x, y, z in floors
        for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1))
    } - floors
    if not floors or not all(map(in_warrens, floors | walls)):
        raise ValueError("Drift Watch Warrens layout outside reserved footprint")

    ground = document["room_ground"]
    tiles = {at: [(ground, 0, None)] for at in floors}
    tiles.update({at: [(ground, 0, None), (document["wall"], 0, None)] for at in walls})
    surface, underground = document["portals"]
    source, surface_return = tuple(surface["from"]), tuple(underground["to"])
    if source[2] != 7 or surface_return[2] != 7 or source == surface_return:
        raise ValueError(
            "Drift Watch Warrens requires distinct surface portal and landing"
        )
    triggers = {}
    for stair in document["stairs"]:
        at = tuple(stair["at"])
        if at not in floors or at in triggers:
            raise ValueError(f"Drift Watch Warrens invalid stair source: {at}")
        triggers[at] = stair["item"], 0, None
    for portal in document["portals"]:
        at = tuple(portal["from"])
        if at in triggers or (at != source and at not in floors):
            raise ValueError(f"Drift Watch Warrens invalid portal source: {at}")
        triggers[at] = document["portal_item"], 0, {"teleport": tuple(portal["to"])}
    inert = {
        tuple(at)
        for at in [
            surface["to"],
            *document["spawn_pads"],
            *(stair["landing"] for stair in document["stairs"]),
        ]
    }
    if not inert <= floors - triggers.keys():
        raise ValueError(
            "Drift Watch Warrens requires inert floor at landings and spawn pads"
        )
    plain = [(document["surface_ground"], 0, None)]
    tiles[source] = plain.copy()
    for at, trigger in triggers.items():
        tiles[at].append(trigger)
    return tiles, {source: plain, surface_return: plain}


def patch_region(raw, path, desired, plain, installed):
    z, rx, ry, sectors = codec.decode_region(raw)
    if path != f"{PLACEMENTS}/{codec.region_name(z, rx, ry)}":
        raise ValueError(f"Drift Watch Warrens region identity differs: {path}")
    before = len(sectors)
    current = {
        (x, y, z): (flags, house, zones, items)
        for _, tiles in sectors
        for x, y, flags, house, zones, items in tiles
    }
    expected = {**plain, **desired} if installed else plain
    owned = {at for at in current if in_warrens(at) or at in plain}
    if owned != expected.keys():
        raise ValueError(f"Drift Watch Warrens occupied or missing tiles: {path}")
    for at, items in expected.items():
        if current[at] != (0, 0, (), items):
            raise ValueError(f"Drift Watch Warrens existing tile differs: {at}")
    if installed:
        return raw, 0

    current.update({at: (0, 0, (), items) for at, items in desired.items()})
    by_sector = defaultdict(list)
    for (x, y, _), cells in current.items():
        by_sector[codec.sector_key(x, y)].append((x, y, *cells))
    encoded = {
        (sy % 8) * 8 + sx % 8: codec.encode_sector_tiles(
            sx, sy, sorted(tiles, key=lambda tile: (tile[1], tile[0]))
        )
        for (sx, sy), tiles in by_sector.items()
    }
    return codec.encode_region(z, rx, ry, encoded), len(encoded) - before


def overlay_outputs(outputs, root=ROOT):
    def read(path):
        return outputs[path] if path in outputs else (root / path).read_bytes()

    raw_descriptor = read(DESCRIPTOR)
    document = json.loads(raw_descriptor)
    if (document["schema"], document["basis"]) != (
        "OTERYN_DRIFT_WATCH_WARRENS/v1",
        "ORIGINAL_OTERYN",
    ):
        raise ValueError("Drift Watch Warrens requires original authored layout")
    index = json.loads(read(INDEX))
    summary = json.loads(read(SUMMARY))
    desired, plain = layout(document)
    counts = Counter(str(at[2]) for at in desired.keys() - plain.keys())
    items = sum(map(len, desired.values())) - len(desired.keys() & plain.keys())
    proof = {
        "basis": document["basis"],
        "path": DESCRIPTOR,
        "sha256": digest(raw_descriptor),
        "tiles_added": sum(counts.values()),
        "items_added": items,
        "tiles_added_by_floor": dict(counts),
    }
    installed = SOURCE in index["source"]
    if (installed and index["source"][SOURCE] != proof) or summary["source"].get(
        SOURCE
    ) != (proof if installed else None):
        raise ValueError("Drift Watch Warrens authored source proof differs")

    palette = index["palette"]
    slots = {row["source_item_id"]: i for i, row in enumerate(palette)}
    for identifier in {
        i for stack in [*desired.values(), *plain.values()] for i, _, _ in stack
    }:
        row = palette[slots[identifier]]
        if (
            row["provisional"]
            or row.get("retired")
            or row["key"] != f"oteryn:item.tibia.i{identifier}"
        ):
            raise ValueError(
                f"Drift Watch Warrens unqualified palette item: {identifier}"
            )
    rows = {row["path"]: row for row in index["regions"]}
    changed = {}
    disk_delta = sector_delta = 0
    for path in sorted({region_path(at) for at in desired.keys() | plain.keys()}):
        region_tiles = {
            at: [(slots[i], depth, attrs) for i, depth, attrs in stack]
            for at, stack in desired.items()
            if region_path(at) == path
        }
        region_plain = {
            at: [(slots[i], depth, attrs) for i, depth, attrs in stack]
            for at, stack in plain.items()
            if region_path(at) == path
        }
        raw = read(path)
        row = rows[path]
        if digest(raw) != row["sha256"]:
            raise ValueError(f"Drift Watch Warrens placement digest differs: {path}")
        new, sectors = patch_region(raw, path, region_tiles, region_plain, installed)
        if installed:
            continue
        row["sha256"] = digest(new)
        row["tiles"] += len(region_tiles.keys() - region_plain.keys())
        row["items"] += sum(map(len, region_tiles.values())) - len(
            region_tiles.keys() & region_plain.keys()
        )
        changed[path] = new
        disk_delta += len(new) - len(raw)
        sector_delta += sectors
    if installed:
        return

    index["totals"]["tiles"] += proof["tiles_added"]
    index["totals"]["items"] += proof["items_added"]
    index["totals"]["sectors"] += sector_delta
    index["source"][SOURCE] = proof
    summary["source"][SOURCE] = proof
    summary["totals"] = index["totals"].copy()
    summary["bytes_on_disk"] += disk_delta
    for floor, added in counts.items():
        summary["tiles_by_floor"][floor] += added
    summary["palette"]["families"]["item"]["occurrences"] += proof["items_added"]
    summary["item_attributes"]["teleport"] += len(document["portals"])
    for stair in document["stairs"]:
        summary["floor_changes"]["by_kind"][stair["kind"]]["occurrences"] += 1
        summary["floor_changes"]["occurrences"] += 1
    outputs.update(changed)
    outputs[INDEX] = canonical(index)
    outputs[SUMMARY] = canonical(summary)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    outputs = {}
    overlay_outputs(outputs, args.root)
    if args.check and outputs:
        raise SystemExit("Drift Watch Warrens authored placement overlay missing")
    for path, data in outputs.items():
        (args.root / path).write_bytes(data)
