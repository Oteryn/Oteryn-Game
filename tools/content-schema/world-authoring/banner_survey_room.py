"""#3631 Windward Survey Room, a standalone native World authoring candidate.

Coordinates are (x, y, legacy z). STEP at ENTRY checks the current stage
before moving the player to LANDING. USE on the return wall sends the player
to the inert RETURN_DESTINATION beside ENTRY. The room contains only terrain.

Daytime Onfroi is beside the entry. Nighttime Onfroi remains at the existing
upstairs placement. The room occupies a new B3 region. The existing source
region is used read-only, including its Order of the Stag proof in
qlane-meta/questpc6/research/callbacks.md and questpc7/research/callbacks.md.
Integration will need generated placement-index and World pin refreshes.
"""

import argparse
import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

import world_region_codec as codec
from convert_world_metadata import canonical

ROOT = Path(__file__).resolve().parents[3]
WORLD = Path("content/world")
PLACEMENTS = WORLD / "placements"
INDEX = (PLACEMENTS / "index.json").as_posix()
SUMMARY = "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
SOURCE = "banner_survey_room"
AUTHORED_CALLBACKS = "content/quests/authored-world-callbacks.json"
SURVEY_CALLBACKS = "content/quests/world-callbacks/r4_windward_survey.json"
CALLBACK_PREFIX = "oteryn:quest-callback/authored-windward-survey-"
ENTRY = (32429, 32489, 5)
RETURN_DESTINATION = (32429, 32490, 5)
APPROACH = (32428, 32490, 5)
ONFROI = {"onfroi_day": (32428, 32489, 5), "onfroi_night": (32429, 32487, 2)}
# The scheduled NPC tables the game server embeds (serve/bundle_npcs).
SCHEDULED_NPCS = (
    "timed-spawns",
    "conditional-contacts",
    "event-presence",
    "seasonal-spawns",
    "cake-placement",
    "daily-world-spawns",
)
ORIGIN = (32516, 32486, 1)
# A central pier splits the approach to the north-facing return marker.
PLAN = (
    "###R###",
    "#.....#",
    "#..#..#",
    "#.....#",
    "#.L...#",
    "#######",
)
ROOM = {
    (ORIGIN[0] + x, ORIGIN[1] + y, ORIGIN[2]): mark
    for y, row in enumerate(PLAN)
    for x, mark in enumerate(row)
}
(LANDING,) = (cell for cell, mark in ROOM.items() if mark == "L")
INSPECT = (LANDING[0], LANDING[1] - 1, LANDING[2])
(RETURN,) = (cell for cell, mark in ROOM.items() if mark == "R")
FLOOR = 416
WALL = 1451
WALKABLE = {".", "L"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def neighbours(cell, diagonals=False):
    x, y, z = cell
    for dx in (-1, 0, 1):
        for dy in (-1, 0, 1):
            if (dx or dy) and (diagonals or abs(dx) + abs(dy) == 1):
                yield x + dx, y + dy, z


def region_path(cell):
    x, y, z = cell
    return PLACEMENTS / codec.region_name(
        z, x // codec.REGION_SIZE, y // codec.REGION_SIZE
    )


def validate_topology(room):
    require(set(room.values()) <= {"#", ".", "L", "R"}, "unknown room tile")
    require(room.get(LANDING) == "L", "landing must be inert walkable ground")
    require(room.get(RETURN) == "R", "return must be blocked")
    require(list(room.values()).count("L") == 1, "ambiguous landing")
    require(list(room.values()).count("R") == 1, "ambiguous return")
    require({region_path(cell) for cell in room} == {region_path(ORIGIN)}, "split room")
    walkable = {cell for cell, mark in room.items() if mark in WALKABLE}
    for cell in walkable:
        require(set(neighbours(cell, diagonals=True)) <= room.keys(), "unenclosed room")
    reached, pending = {LANDING}, [LANDING]
    while pending:
        for cell in neighbours(pending.pop()):
            if cell in walkable and cell not in reached:
                reached.add(cell)
                pending.append(cell)
    require(reached == walkable, "disconnected survey floor")
    require(room.get(INSPECT) == ".", "inspection must use an existing walkable floor")
    require(
        len(reached.intersection(neighbours(RETURN))) == 1, "ambiguous return stance"
    )
    require(RETURN not in neighbours(LANDING, diagonals=True), "landing beside return")
    require(
        any(cell not in room for cell in neighbours(RETURN)),
        "return is not on the perimeter",
    )


def read_json(path):
    return json.loads(path.read_bytes())


def candidate_bytes(root, outputs, path):
    key = path.as_posix()
    return outputs[key] if key in outputs else (root / path).read_bytes()


def native_tiles(root, regions, cells, outputs):
    wanted = {region_path(cell) for cell in cells}
    tiles = {}
    for path in wanted:
        present = path.as_posix() in outputs or (root / path).exists()
        require(present == (path in regions), f"unindexed or missing region {path}")
        if path not in regions:
            continue
        raw = candidate_bytes(root, outputs, path)
        require(
            hashlib.sha256(raw).hexdigest() == regions[path], f"region drift {path}"
        )
        z, _, _, sectors = codec.decode_region(raw)
        for _, sector in sectors:
            for tile in sector:
                cell = (*tile[:2], z)
                if cell in cells:
                    tiles[cell] = tile[2:]
    return tiles


def terrain_slots(root, palette):
    ids = {FLOOR: ("ground", True), WALL: ("wall", False)}
    records = {
        row["client_projection"]["value"]["appearance_id"]: row
        for path in (root / WORLD / "terrain").glob("terrain-*.json")
        for row in read_json(path)["records"]
        if row["client_projection"]["state"] == "KNOWN"
        and row["client_projection"]["value"]["appearance_id"] in ids
    }
    slots = {}
    for appearance, (kind, walkable) in ids.items():
        row = records[appearance]
        require(
            row["kind"] == {"state": "KNOWN", "value": kind}
            and row["walkable"] == {"state": "KNOWN", "value": walkable}
            and row["floor_change"].get("value", "none") == "none",
            f"unexpected native terrain facts for appearance {appearance}",
        )
        (slots[appearance],) = (
            i
            for i, entry in enumerate(palette)
            if entry["key"] == f"oteryn:item.tibia.i{appearance}"
            and entry["source_item_id"] == appearance
            and not entry["provisional"]
            and not entry.get("scoped_spawn_ground")
            and not entry.get("retired")
        )
    return slots


def positions(value, field=""):
    """Read coordinate objects and the named legacy position arrays."""
    if isinstance(value, dict):
        z = value.get("z", value.get("floor"))
        xyz = (value.get("x"), value.get("y"), z)
        if all(type(axis) is int for axis in xyz):
            yield xyz[0], xyz[1], abs(z)
        for key, child in value.items():
            yield from positions(child, key)
    elif isinstance(value, list):
        if (
            field in {"position", "doors", "tiles", "anchor"}
            and len(value) == 3
            and all(type(axis) is int for axis in value)
        ):
            yield value[0], value[1], abs(value[2])
        for child in value:
            yield from positions(child, field)


def npc_cells(value):
    """Read every cell of the scheduled NPC tables, whatever their row shape."""
    if isinstance(value, dict):
        yield from positions({axis: value.get(axis) for axis in ("x", "y", "floor")})
        value = list(value.values())
    if isinstance(value, list):
        # Cells are [x, y, z]; presence rows end in x, y, floor and a flag.
        for x, y, z in zip(value, value[1:], value[2:]):
            if type(x) is type(y) is type(z) is int and min(x, y) > 30000:
                yield x, y, abs(z)
        for child in value:
            yield from npc_cells(child)


def check_reserved_cells(root, cells, outputs, target, index):
    authored_props = index.get("authored_props", [])
    require(
        isinstance(authored_props, list)
        and all(
            isinstance(row, dict) and isinstance(row.get("path"), str)
            for row in authored_props
        ),
        "invalid authored_props",
    )
    authored_paths = [row["path"] for row in authored_props]
    # The raw converter has not installed the QuestPC7 descriptor yet.
    if "authored_props" not in index:
        questpc7_props = (PLACEMENTS / "authored-questpc7.json").as_posix()
        if questpc7_props in outputs or (root / questpc7_props).exists():
            authored_paths.append(questpc7_props)
    # Read the accepted placement families and spatial selectors. Held NPCs
    # and spawns do not occupy native cells.
    patterns = (
        "content/world/npc-placements/placements-*.json",
        "content/world/spawns/spawns-*.json",
        "content/world/transitions/teleports-*.json",
        "content/world/areas/*/*.json",
        "imports/cipsoft-staticdata/map/subareas/subareas-*.json",
        "content/houses/houses-*.json",
        "content/quests/world-callbacks.json",
        "content/quests/world-callbacks/*.json",
        "content/quests/questpc7-world-callbacks.json",
        "content/quests/native-scene-callbacks.json",
        "content/quests/native-world-callback-bindings.json",
        "content/quests/shared-access-callbacks.json",
        "content/quests/shared-outfit-callbacks.json",
        AUTHORED_CALLBACKS,
        "content/encounters/world-changes/layers.json",
        *authored_paths,
    )
    for pattern in patterns:
        paths = {path.relative_to(root) for path in root.glob(pattern)}
        paths.update(Path(path) for path in outputs if Path(path).match(pattern))
        require(paths, f"missing placement evidence {pattern}")
        for path in sorted(paths):
            raw = candidate_bytes(root, outputs, path)
            require(target.encode() not in raw, f"external region binding in {path}")
            document = json.loads(raw)
            if path.as_posix() == AUTHORED_CALLBACKS:
                owned = {CALLBACK_PREFIX + "entry", CALLBACK_PREFIX + "return"}
                document = [
                    row for row in document["callbacks"] if row["key"] not in owned
                ]
            if path.as_posix() == SURVEY_CALLBACKS:
                # The survey owns one STEP on the floor, without a destination.
                document = [
                    row
                    for row in document["callbacks"]
                    if not (
                        row["key"] == CALLBACK_PREFIX + "inspect"
                        and row["trigger"] == "step_in"
                        and row["teleport"] is None
                        and not row["passages"]
                        and set(positions(row)) == {INSPECT}
                    )
                ]
            overlap = cells.intersection(positions(document))
            require(not overlap, f"reserved cells {sorted(overlap)} in {path.name}")

    contacts = {
        name: read_json(root / f"content/npcs/{name}.json") for name in SCHEDULED_NPCS
    }
    fixed = {
        row[0]: tuple(row[1]["Fixed"])
        for row in contacts["timed-spawns"]["spawns"]
        if "Fixed" in row[1]
    }
    for name, cell in ONFROI.items():
        require(fixed.get(f"oteryn:npc.{name}") == cell, f"{name} moved")
    scheduled = set(npc_cells(contacts))
    require(len(scheduled) >= len(fixed) // 2, "scheduled NPC cells are missing")
    require(cells.isdisjoint(scheduled), "candidate overlaps a scheduled NPC")


def build_room(root=ROOT):
    """Validate the accepted World and return (new region path, B3 bytes) in memory."""
    outputs = {}
    overlay_outputs(outputs, root)
    target = region_path(ORIGIN)
    return target, candidate_bytes(root, outputs, target)


def _build_room(root, outputs, index):
    validate_topology(ROOM)
    regions = {Path(row["path"]): row["sha256"] for row in index["regions"]}
    target = region_path(ORIGIN)
    # The overlay verifies any owned copy separately against the generated bytes.
    regions.pop(target, None)

    # Clear one tile around the footprint and directly above and below it.
    adjacent = set(ROOM)
    for cell in ROOM:
        adjacent.update(neighbours(cell, diagonals=True))
    clearance = {(x, y, z + dz) for x, y, z in adjacent for dz in (-1, 0, 1)}
    surface = {ENTRY, APPROACH, RETURN_DESTINATION}
    require(
        ENTRY in neighbours(RETURN_DESTINATION)
        and APPROACH in neighbours(RETURN_DESTINATION)
        and ONFROI["onfroi_day"] in neighbours(APPROACH)
        and ONFROI["onfroi_day"] in neighbours(ENTRY),
        "native approach lost its connection",
    )
    world = read_json(root / WORLD / "worlds/worlds-00000-00000.json")["records"][0][
        "declaration"
    ]
    bounds = world["bounds"]
    require(
        all(
            bounds["min_x"] <= x < bounds["max_x_exclusive"]
            and bounds["min_y"] <= y < bounds["max_y_exclusive"]
            and z in world["floors"]
            for x, y, z in clearance | surface
        ),
        "candidate outside accepted World",
    )
    tiles = native_tiles(
        root,
        regions,
        (clearance | surface | set(ONFROI.values()))
        - {cell for cell in clearance if region_path(cell) == target},
        outputs,
    )
    require(clearance.isdisjoint(tiles), "survey footprint or clearance already tiled")
    require(set(ONFROI.values()) <= tiles.keys(), "scheduled Onfroi tile is missing")
    slots = terrain_slots(root, index["palette"])
    for cell in surface:
        require(
            tiles.get(cell) == (0, 0, (), [(slots[FLOOR], 0, None)]),
            f"native seam is not inert ground at {cell}",
        )
    check_reserved_cells(root, clearance | surface, outputs, target.as_posix(), index)
    masks = root / "content/cyclopedia/source-membership-candidate.jsonl"
    with masks.open() as records:
        for line in records:
            record = json.loads(line)
            if not record["native_membership_admitted"]:
                continue
            membership = record["membership"]
            anchor = membership["source_anchor"]
            if anchor["z"] != ORIGIN[2]:
                continue
            for row, begin, end in membership["runs_row_begin_end_exclusive"]:
                require(
                    all(
                        y != anchor["y"] + row or not begin <= x - anchor["x"] < end
                        for x, y, _ in ROOM
                    ),
                    f"room overlaps admitted subarea {record['source_id']}",
                )

    sectors = defaultdict(list)
    for (x, y, _), mark in ROOM.items():
        stack = [(slots[FLOOR], 0, None)]
        if mark not in WALKABLE:
            stack.append((slots[WALL], 0, None))
        sectors[codec.sector_key(x, y)].append((x, y, 0, 0, (), stack))
    side = codec.SECTORS_PER_SIDE
    payloads = {
        (sy % side) * side + sx % side: codec.encode_sector_tiles(sx, sy, tiles)
        for (sx, sy), tiles in sectors.items()
    }
    x, y, z = ORIGIN
    return codec.encode_region(
        z, x // codec.REGION_SIZE, y // codec.REGION_SIZE, payloads
    )


def _check_stag_proof(root, outputs, rows):
    path = region_path(ENTRY)
    pin = rows[path.as_posix()]["sha256"]
    require(
        hashlib.sha256(candidate_bytes(root, outputs, path)).hexdigest() == pin,
        "Stag region bytes differ from candidate index",
    )
    for lane in ("questpc6", "questpc7"):
        evidence = (root / "qlane-meta" / lane / "research/callbacks.md").read_text()
        require(
            f"{path.as_posix()}, SHA256 {pin} " in evidence,
            f"Stag region differs from {lane} external proof",
        )


def _check_capture(root, outputs, index, summary):
    """Check index-row counts and B3 headers without decoding the World."""
    rows = index["regions"]
    paths = [row["path"] for row in rows]
    require(
        paths == sorted(set(paths)) == index["shards"], "placement shard list drift"
    )
    totals = {"regions": len(rows), "sectors": 0, "items": 0, "tiles": 0}
    floors = Counter()
    size = 0
    for row in rows:
        path = Path(row["path"])
        raw = candidate_bytes(root, outputs, path)
        z, rx, ry, table = codec.parse_region(raw)
        require(
            path == PLACEMENTS / codec.region_name(z, rx, ry),
            f"B3 header drift at {path}",
        )
        floors[str(z)] += row["tiles"]
        totals["tiles"] += row["tiles"]
        totals["items"] += row["items"]
        totals["sectors"] += len(table)
        size += len(raw)
    palette = summary["palette"]
    occurrences = sum(row["occurrences"] for row in palette["families"].values())
    require(
        totals == index["totals"] == summary["totals"]
        and floors == summary["tiles_by_floor"]
        and size == summary["bytes_on_disk"]
        and summary["source"] == index["source"]
        and palette["entries"] == len(index["palette"])
        and occurrences + palette["provisional"]["occurrences"] == totals["items"],
        "world base capture accounting drift",
    )


def overlay_outputs(outputs, root=ROOT):
    """Add the survey room to candidate outputs without writing any files."""
    index = json.loads(candidate_bytes(root, outputs, Path(INDEX)))
    summary = json.loads(candidate_bytes(root, outputs, Path(SUMMARY)))
    rows = {row["path"]: row for row in index["regions"]}
    _check_stag_proof(root, outputs, rows)
    path = region_path(ORIGIN)
    key = path.as_posix()
    installed = SOURCE in index["source"]
    require(installed == (key in rows), "survey region ownership conflict")
    require(installed or key not in outputs, "unowned candidate survey region")

    raw = _build_room(root, outputs, index)
    _, _, _, sectors = codec.decode_region(raw)
    tiles = sum(len(tiles) for _, tiles in sectors)
    items = sum(len(tile[5]) for _, tiles in sectors for tile in tiles)
    row = {
        "path": key,
        "sha256": hashlib.sha256(raw).hexdigest(),
        "tiles": tiles,
        "items": items,
    }
    proof = {
        "basis": "OTERYN_ORIGINAL",
        "region": key,
        "sha256": row["sha256"],
        "tiles_added": tiles,
        "items_added": items,
    }
    if (root / path).exists():
        disk_index = read_json(root / INDEX)
        require(
            disk_index["source"].get(SOURCE) == proof
            and [entry for entry in disk_index["regions"] if entry["path"] == key]
            == [row]
            and (root / path).read_bytes() == raw,
            "unowned or drifted survey region on disk",
        )
    if installed:
        require(
            index["source"][SOURCE] == proof
            and rows[key] == row
            and candidate_bytes(root, outputs, path) == raw,
            "installed survey region drift",
        )
        _check_capture(root, outputs, index, summary)
        return

    _check_capture(root, outputs, index, summary)
    rows[key] = row
    index["regions"] = [rows[name] for name in sorted(rows)]
    index["shards"] = sorted(rows)
    for count, delta in {
        "regions": 1,
        "sectors": len(sectors),
        "tiles": tiles,
        "items": items,
    }.items():
        index["totals"][count] += delta
    index["source"][SOURCE] = proof
    summary["source"] = index["source"]
    summary["totals"] = index["totals"].copy()
    summary["bytes_on_disk"] += len(raw)
    floor = str(ORIGIN[2])
    summary["tiles_by_floor"][floor] = summary["tiles_by_floor"].get(floor, 0) + tiles
    summary["palette"]["families"]["item"]["occurrences"] += items
    _check_capture(root, {**outputs, key: raw}, index, summary)
    outputs.update({key: raw, INDEX: canonical(index), SUMMARY: canonical(summary)})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    outputs = {}
    overlay_outputs(outputs)
    if args.apply:
        for path, raw in outputs.items():
            (ROOT / path).write_bytes(raw)
    print(f"{region_path(ORIGIN)} candidate: {len(ROOM)} new tiles")
    print(f"Entry {ENTRY} -> {LANDING}; return {RETURN} -> {RETURN_DESTINATION}")
