"""Use the admitted lobby-return carrier at the two castle lobby entrances."""

import hashlib
import json

import world_region_codec as codec
from quest_chest_bindings import INDEX, SUMMARY, canonical

REGION = "content/world/placements/region-z01-x132-y127.b3"
OLD_CARRIER = 36973
CARRIER = 37000
LANDING = (33681, 32685, 15)
ENTRANCES = {
    (33973, 32635, 1): (53873, 53886, 53874),
    (33973, 32636, 1): (53873, 53890, 53875),
}
PROVENANCE_KEY = "maior_domus_lobby_portals"
PROVENANCE = {
    "basis": "OTERYN_ORIGINAL_CARRIER_REPAIR",
    "source_equivalence": False,
    "authoring": "tools/content-schema/world-authoring/maior_domus_lobby_portals.py",
    "source_item_id": OLD_CARRIER,
    "carrier_item_id": CARRIER,
    "cells": [list(at) for at in ENTRANCES],
    "destination": list(LANDING),
}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def overlay_region(raw, palette, *, applied=False):
    z, rx, ry, regions = codec.decode_region(raw)
    if (z, rx, ry) != (1, 132, 127):
        raise ValueError("Maior Domus castle portal region differs")
    admitted = {}
    for item in (OLD_CARRIER, CARRIER):
        slots = [
            slot
            for slot, entry in enumerate(palette)
            if entry["source_item_id"] == item
            and entry["key"] == f"oteryn:item.tibia.i{item}"
            and not entry["provisional"]
        ]
        if len(slots) != 1:
            raise ValueError(f"Maior Domus portal requires one admitted Item {item}")
        admitted[item] = slots[0]

    pending = dict(ENTRANCES)
    sectors = {}
    current = CARRIER if applied else OLD_CARRIER
    for local, tiles in regions:
        for i, (x, y, flags, house, zones, items) in enumerate(tiles):
            at = (x, y, z)
            expected = pending.pop(at, None)
            if expected is None:
                continue
            stack = tuple(
                (palette[slot]["source_item_id"], depth, attrs)
                for slot, depth, attrs in items
            )
            if (
                flags
                or house
                or zones
                or stack
                != (
                    *((item, 0, None) for item in expected),
                    (current, 0, {"teleport": LANDING}),
                )
                or items[-1][0] != admitted[current]
            ):
                raise ValueError(f"Maior Domus castle portal stack differs at {at}")
            if not applied:
                _, depth, attrs = items[-1]
                tiles[i] = (
                    x,
                    y,
                    flags,
                    house,
                    zones,
                    [*items[:-1], (admitted[CARRIER], depth, attrs)],
                )
        if not applied:
            sx, sy = codec.sector_key(*tiles[0][:2])
            sectors[local] = codec.encode_sector_tiles(sx, sy, tiles)
    if pending:
        raise ValueError(f"Missing Maior Domus castle portals: {sorted(pending)}")
    return raw if applied else codec.encode_region(z, rx, ry, sectors)


def overlay_outputs(outputs):
    index = json.loads(outputs[INDEX])
    summary = json.loads(outputs[SUMMARY])
    if index["source"] != summary["source"]:
        raise ValueError("Maior Domus castle portal source metadata differs")
    previous = index["source"].get(PROVENANCE_KEY)
    if previous is not None and previous != PROVENANCE:
        raise ValueError("Maior Domus castle portal provenance differs")
    [region] = [row for row in index["regions"] if row["path"] == REGION]
    raw = outputs[REGION]
    if region["sha256"] != digest(raw):
        raise ValueError("Maior Domus castle portal region pin differs")
    repaired = overlay_region(raw, index["palette"], applied=previous is not None)
    if previous is not None:
        return
    region["sha256"] = digest(repaired)
    summary["bytes_on_disk"] += len(repaired) - len(raw)
    index["source"][PROVENANCE_KEY] = PROVENANCE
    summary["source"] = index["source"]
    outputs.update(
        {REGION: repaired, INDEX: canonical(index), SUMMARY: canonical(summary)}
    )


def transition_entrance(record):
    """Match the exact retained source binding, identity and destination."""
    from convert_world_metadata import (
        MAP_NAMESPACE,
        REVISION,
        binding,
        position,
    )

    declaration = record["declaration"]
    start = declaration["from"]
    at = (start["x"], start["y"], start["floor"])
    if at not in ENTRANCES:
        return None
    x, y, z = at
    key = f"oteryn:transition.teleport.x{x}_y{y}_z{z}"
    original = binding("Transition", key, MAP_NAMESPACE, f"{x},{y},{z}:{OLD_CARRIER}")
    if (
        declaration["identity"] == {"key": key, "revision": REVISION}
        and declaration["transition_kind"] == "teleport"
        and start == position(*at)
        and declaration["to"] == position(*LANDING)
        and record["source_bindings"] == [original]
    ):
        return at
    return None


def patch_transitions(records, items):
    """Point the two published transitions at their new carrier; retain donor evidence."""
    from convert_world_metadata import ref

    keys = [f"oteryn:item.tibia.i{item}" for item in (OLD_CARRIER, CARRIER)]
    if any(
        items.get(item) != key
        for item, key in zip((OLD_CARRIER, CARRIER), keys, strict=True)
    ):
        raise ValueError("Maior Domus castle portal Item key differs")
    old, new = (ref("Item", key) for key in keys)
    pending = set(ENTRANCES)
    for record in records:
        at = transition_entrance(record)
        if at is None:
            continue
        declaration = record["declaration"]
        if at not in pending or declaration["object"] not in (old, new):
            raise ValueError(f"Maior Domus castle portal transition differs at {at}")
        declaration["object"] = new
        pending.remove(at)
    if pending:
        raise ValueError(
            f"Missing Maior Domus castle portal transitions: {sorted(pending)}"
        )
