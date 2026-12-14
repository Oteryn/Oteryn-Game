"""Generate the original Drift Watch quarry terrain from its bounded layout."""

import argparse
import base64
import hashlib
import json
import os
import re
import stat
from collections import defaultdict
from pathlib import Path

import world_region_codec as codec

ROOT = Path(__file__).resolve().parents[3]
PLACEMENTS = "content/world/placements"
INDEX = f"{PLACEMENTS}/index.json"
REGION = f"{PLACEMENTS}/region-z10-x127-y121.b3"
SUMMARY = "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
DESCRIPTOR = "tools/content-schema/world-authoring/samples/drift-watch-quarry.json"
QUARRY_OUTPUTS = (REGION, INDEX, SUMMARY)
OUTPUTS = (REGION, f"{PLACEMENTS}/region-z11-x127-y121.b3", INDEX, SUMMARY)
RECOVERY_INPUTS = (
    DESCRIPTOR,
    "tools/content-schema/world-authoring/quarry-cistern.json",
    "tools/world-bundle-compiler/drift-watch-warrens-spawns.json",
    "tools/world-bundle-compiler/quarry-survey-spawns.json",
)
RECOVERY = "tmp/drift-watch-quarry-recovery.json"
SOURCE = "drift_watch_quarry"
SCHEMA = "OTERYN_DRIFT_WATCH_QUARRY/v1"
AREA = (32514, 31020, 32537, 31039)
FLOOR = 10
REGION_X, REGION_Y = 127, 121
PORTAL_ITEM = 1949
PORTAL_SOURCE = (32516, 31030, FLOOR)
PORTAL_DESTINATION = (32516, 31027, 9)


def canonical(document):
    return (json.dumps(document, sort_keys=True, separators=(",", ":")) + "\n").encode()


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def in_area(x, y):
    west, north, east, south = AREA
    return west <= x <= east and north <= y <= south


def validate_return_portal(document: dict) -> None:
    pads = document.get("pads")
    if (
        not isinstance(pads, dict)
        or pads.get("departure") != list(PORTAL_SOURCE[:2])
        or document.get("portal_item") != PORTAL_ITEM
        or document.get("portals")
        != [{"from": list(PORTAL_SOURCE), "to": list(PORTAL_DESTINATION)}]
    ):
        raise ValueError("Drift Watch quarry requires its independent return portal")


def layout(document):
    if (
        document["schema"] != SCHEMA
        or document["basis"] != "ORIGINAL_OTERYN"
        or document["floor"] != FLOOR
        or tuple(document["bounds"]) != AREA
    ):
        raise ValueError("Drift Watch quarry requires its authored placement scope")

    def cells(rectangles):
        extent = set()
        for west, north, east, south in rectangles:
            if (
                west > east
                or north > south
                or not in_area(west, north)
                or not in_area(east, south)
            ):
                raise ValueError("Drift Watch quarry rectangle outside reserved bounds")
            extent.update(
                (x, y) for y in range(north, south + 1) for x in range(west, east + 1)
            )
        return extent

    floor = cells(document["rooms"])
    spoil = cells(document["spoil"])
    if not spoil <= floor:
        raise ValueError("Drift Watch quarry spoil must be inside the room")
    walkable = floor - spoil
    walls = spoil | (
        {
            (x + dx, y + dy)
            for x, y in floor
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1))
        }
        - floor
    )
    if not all(in_area(x, y) for x, y in walls):
        raise ValueError("Drift Watch quarry outer wall exceeds its bounds")
    pads = [tuple(at) for at in document["pads"].values()]
    if len(set(pads)) != len(pads) or not set(pads) <= walkable:
        raise ValueError("Drift Watch quarry requires distinct walkable pads")
    validate_return_portal(document)

    ground = document["ground"]
    return {at: [ground] for at in walkable} | {
        at: [ground, document["wall"]] for at in walls
    }


def authored_tiles(document, palette):
    desired = layout(document)
    slots = {row["source_item_id"]: i for i, row in enumerate(palette)}
    for item in (document["ground"], document["wall"], PORTAL_ITEM):
        slot = palette[slots[item]]
        if (
            slot["provisional"]
            or slot.get("retired")
            or slot["key"] != f"oteryn:item.tibia.i{item}"
        ):
            raise ValueError(f"Drift Watch quarry unqualified palette item: {item}")
    tiles = {
        (x, y): (x, y, 0, 0, (), [(slots[item], 0, None) for item in stack])
        for (x, y), stack in desired.items()
    }
    at = PORTAL_SOURCE[:2]
    ground = tiles[at][5]
    tiles[at] = (
        *tiles[at][:5],
        [*ground, (slots[PORTAL_ITEM], 0, {"teleport": PORTAL_DESTINATION})],
    )
    return tiles


def quarry_outputs(outputs, root=ROOT):
    def read(path):
        return outputs[path] if path in outputs else (root / path).read_bytes()

    raw_descriptor = read(DESCRIPTOR)
    document = json.loads(raw_descriptor)
    index = json.loads(read(INDEX))
    summary = json.loads(read(SUMMARY))
    tiles = authored_tiles(document, index["palette"])
    added_items = sum(len(tile[5]) for tile in tiles.values())
    proof = {
        "basis": document["basis"],
        "path": DESCRIPTOR,
        "sha256": digest(raw_descriptor),
        "tiles_added": len(tiles),
        "items_added": added_items,
        "tiles_added_by_floor": {str(FLOOR): len(tiles)},
    }

    (region,) = (row for row in index["regions"] if row["path"] == REGION)
    raw = read(REGION)
    if digest(raw) != region["sha256"]:
        raise ValueError("Drift Watch quarry region digest differs")
    z, rx, ry, sectors = codec.decode_region(raw)
    if (z, rx, ry) != (FLOOR, REGION_X, REGION_Y):
        raise ValueError("Drift Watch quarry region identity differs")
    existing = {
        (tile[0], tile[1]): tile
        for _, entries in sectors
        for tile in entries
        if in_area(tile[0], tile[1])
    }
    if SOURCE in index["source"]:
        if (
            index["source"][SOURCE] != proof
            or summary["source"].get(SOURCE) != proof
            or existing != tiles
        ):
            raise ValueError("Drift Watch quarry published terrain or proof differs")
        return
    if existing or SOURCE in summary["source"]:
        raise ValueError("Drift Watch quarry source area is not vacant")

    appended = defaultdict(list)
    for (x, y), tile in tiles.items():
        sx, sy = codec.sector_key(x, y)
        appended[(sy % 8) * 8 + sx % 8].append(tile)
    all_sectors = dict(sectors)
    for local, added in appended.items():
        all_sectors.setdefault(local, []).extend(added)
    encoded = {
        local: codec.encode_sector_tiles(
            rx * 8 + local % 8,
            ry * 8 + local // 8,
            sorted(entries, key=lambda tile: (tile[1], tile[0])),
        )
        for local, entries in all_sectors.items()
    }
    region_raw = codec.encode_region(z, rx, ry, encoded)
    region["sha256"] = digest(region_raw)
    region["tiles"] += len(tiles)
    region["items"] += added_items
    index["totals"]["sectors"] += len(encoded) - len(sectors)
    index["totals"]["tiles"] += len(tiles)
    index["totals"]["items"] += added_items
    index["source"][SOURCE] = proof
    summary["source"][SOURCE] = proof
    summary["totals"] = index["totals"].copy()
    summary["tiles_by_floor"][str(FLOOR)] += len(tiles)
    summary["bytes_on_disk"] += len(region_raw) - len(raw)
    summary["palette"]["families"]["item"]["occurrences"] += added_items
    summary["item_attributes"]["teleport"] += 1
    outputs.update(
        {REGION: region_raw, INDEX: canonical(index), SUMMARY: canonical(summary)}
    )


def overlay_outputs(outputs, root=ROOT):
    from quarry_cistern_mount import placement_outputs

    return placement_outputs(outputs, root, quarry_outputs, authored_tiles)


def replace_bytes(path, data, stage):
    staged = stage.open("xb")
    try:
        with staged:
            staged.write(data)
        mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o600
        stage.chmod(mode)
        os.replace(stage, path)
    finally:
        stage.unlink(missing_ok=True)


def publish(root, check, recover_only):
    import fcntl

    receipt = root / RECOVERY
    stage = receipt.with_suffix(".stage")
    if recover_only and not (receipt.exists() or stage.exists()):
        return
    # Both standalone retries and the early regeneration step take this lock.
    lock = os.open(root / PLACEMENTS, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(lock, fcntl.LOCK_SH if check else fcntl.LOCK_EX)
        if not check:
            # A killed writer can leave only this slot in the ignored tmp directory.
            stage.unlink(missing_ok=True)
        if receipt.exists():
            if check:
                raise ValueError("Drift Watch quarry terrain publication is pending")
            recover_publication(root, receipt, stage)
        # A recovered Quarry-only receipt can still need the Cistern overlay.
        if not recover_only:
            before = {path: (root / path).read_bytes() for path in OUTPUTS}
            inputs = {path: (root / path).read_bytes() for path in RECOVERY_INPUTS}
            outputs = {**before, **inputs}
            overlay_outputs(outputs, root)
            if outputs.keys() != before.keys() | inputs.keys():
                raise ValueError(
                    "Drift Watch quarry publication has unexpected outputs"
                )
            if all(outputs[path] == before[path] for path in OUTPUTS):
                return
            if check:
                raise ValueError("Drift Watch quarry terrain overlay missing")

            pending = canonical(
                {
                    "inputs": {path: digest(data) for path, data in inputs.items()},
                    "before": {path: digest(before[path]) for path in OUTPUTS},
                    "after": {
                        path: base64.b64encode(outputs[path]).decode("ascii")
                        for path in OUTPUTS
                    },
                }
            )
            receipt.parent.mkdir(exist_ok=True)
            replace_bytes(
                receipt, digest(pending).encode("ascii") + b"\n" + pending, stage
            )
            recover_publication(root, receipt, stage)
    finally:
        os.close(lock)


def recover_publication(root, receipt, stage):
    checksum, _, raw = receipt.read_bytes().partition(b"\n")
    if checksum != digest(raw).encode("ascii"):
        raise ValueError("Drift Watch quarry recovery receipt digest differs")
    pending = json.loads(raw)
    if (
        not isinstance(pending, dict)
        or pending.keys() != {"inputs", "before", "after"}
        or any(not isinstance(value, dict) for value in pending.values())
        or canonical(pending) != raw
    ):
        raise ValueError("Unexpected Drift Watch quarry recovery receipt")
    legacy = pending["inputs"].keys() == {DESCRIPTOR}
    input_paths = (DESCRIPTOR,) if legacy else RECOVERY_INPUTS
    output_paths = QUARRY_OUTPUTS if legacy else OUTPUTS
    if (
        pending["inputs"].keys() != set(input_paths)
        or any(pending[key].keys() != set(output_paths) for key in ("before", "after"))
        or any(
            not isinstance(value, str) or re.fullmatch(r"[a-f0-9]{64}", value) is None
            for key in ("inputs", "before")
            for value in pending[key].values()
        )
        or any(not isinstance(value, str) for value in pending["after"].values())
    ):
        raise ValueError(
            "Unexpected Drift Watch quarry recovery receipt paths or values"
        )
    inputs = {path: (root / path).read_bytes() for path in input_paths}
    if {path: digest(data) for path, data in inputs.items()} != pending["inputs"]:
        raise ValueError("Source input set differs during Drift Watch quarry recovery")
    desired = {
        path: base64.b64decode(pending["after"][path], validate=True)
        for path in output_paths
    }
    current = {path: (root / path).read_bytes() for path in output_paths}
    if legacy:
        from quarry_cistern import SOURCE as CISTERN_SOURCE
        from quarry_cistern_mount import placement_outputs

        if any(
            CISTERN_SOURCE in json.loads(current[path])["source"]
            for path in (INDEX, SUMMARY)
        ):
            # Cistern supersedes this receipt only if its resident replay proves
            # these exact Quarry predecessor bytes. Nothing is rolled back.
            placement_outputs(
                current,
                root,
                quarry_outputs,
                authored_tiles,
                expected_quarry_predecessor=desired,
            )
            receipt.unlink()
            return
        layout(json.loads(inputs[DESCRIPTOR]))
    # Verify the full set before repairing anything. A partially replaced
    # file, an edit outside this producer, or an unexpected receipt is fatal.
    replacements = {}
    for path in output_paths:
        if current[path] == desired[path]:
            continue
        if digest(current[path]) != pending["before"][path]:
            raise ValueError(f"{path} differs during Drift Watch quarry recovery")
        replacements[path] = desired[path]
    for path, data in replacements.items():
        replace_bytes(root / path, data, stage)
    receipt.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument(
        "--recover", action="store_true", help="finish a pending publication"
    )
    args = parser.parse_args()
    try:
        publish(args.root, args.check, args.recover)
    except (OSError, ValueError) as error:
        raise SystemExit(f"FAIL {error}") from error
