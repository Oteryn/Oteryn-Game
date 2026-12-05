"""Repair three lobby cells using an already admitted neighboring Oteryn surface."""

import hashlib
import json

import world_region_codec as codec
from quest_chest_bindings import INDEX, SUMMARY, canonical

REGION = "content/world/placements/region-z15-x131-y127.b3"
PROVENANCE_KEY = "maior_domus_lobby_surface"
OLD_GROUND = 53910
GROUND = 53882
ANCHOR = (33681, 32685)
STACK_TAILS = {
    (33679, 32684): ((53874, 0, None), (37000, 0, {"teleport": (33975, 32636, 1)})),
    (33679, 32685): ((19946, 0, None), (53874, 0, None)),
    (33680, 32685): ((19955, 0, None), (53874, 0, None)),
}
PROVENANCE = {
    "basis": "OTERYN_ORIGINAL_SURFACE_REPAIR",
    "source_equivalence": False,
    "authoring": "tools/content-schema/world-authoring/maior_domus_lobby_surface.py",
    "replacement_key": "oteryn:item.tibia.i53882",
    "replaced_provisional_id": OLD_GROUND,
    "anchor": [*ANCHOR, 15],
    "cells": [[x, y, 15] for x, y in STACK_TAILS],
}


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def overlay_region(raw, palette, *, repaired=False):
    """Match the full original footprint and change only each plain ground entry."""
    z, rx, ry, regions = codec.decode_region(raw)
    if (z, rx, ry) != (15, 131, 127):
        raise ValueError("Maior Domus lobby source region differs")
    admitted = [
        slot
        for slot, entry in enumerate(palette)
        if entry["source_item_id"] == GROUND
        and entry["key"] == PROVENANCE["replacement_key"]
        and not entry["provisional"]
    ]
    if len(admitted) != 1:
        raise ValueError("Maior Domus lobby requires one admitted neighboring ground")
    required = {
        ANCHOR: ((GROUND, 0, None), (53874, 0, None)),
        **{
            cell: ((GROUND if repaired else OLD_GROUND, 0, None), *tail)
            for cell, tail in STACK_TAILS.items()
        },
    }

    sectors = {}
    for local, tiles in regions:
        for i, (x, y, flags, house, zones, items) in enumerate(tiles):
            cell = (x, y)
            expected = required.pop(cell, None)
            if expected is None:
                continue
            stack = tuple(
                (palette[slot]["source_item_id"], depth, attrs)
                for slot, depth, attrs in items
            )
            if flags or house or zones or stack != expected:
                raise ValueError(f"Maior Domus lobby stack differs at {cell}")
            if (cell == ANCHOR or repaired) and items[0][0] != admitted[0]:
                raise ValueError(f"Maior Domus lobby ground binding differs at {cell}")
            if cell == (33679, 32684):
                portal = palette[items[-1][0]]
                if portal["provisional"] or portal["key"] != "oteryn:item.tibia.i37000":
                    raise ValueError("Maior Domus lobby return portal binding differs")
            if cell in STACK_TAILS and not repaired:
                old = palette[items[0][0]]
                if not old["provisional"] or old["key"] != (
                    "donor:crystalserver@00ce02a5:item/53910"
                ):
                    raise ValueError(
                        f"Maior Domus lobby provisional ground differs at {cell}"
                    )
                tiles[i] = (
                    x,
                    y,
                    flags,
                    house,
                    zones,
                    [(admitted[0], 0, None), *items[1:]],
                )
        if not repaired:
            sx, sy = codec.sector_key(*tiles[0][:2])
            sectors[local] = codec.encode_sector_tiles(sx, sy, tiles)
    if required:
        raise ValueError(f"missing Maior Domus lobby footprint: {sorted(required)}")
    return raw if repaired else codec.encode_region(z, rx, ry, sectors)


def overlay_outputs(outputs, *, declared):
    """Apply the first-party overlay after the pinned Crystal placements are built."""
    index = json.loads(outputs[INDEX])
    summary = json.loads(outputs[SUMMARY])
    if index["source"] != summary["source"]:
        raise ValueError("Maior Domus lobby source metadata differs between outputs")
    previous = index["source"].get(PROVENANCE_KEY)
    if previous is not None and previous != PROVENANCE:
        raise ValueError("Maior Domus lobby repair provenance differs")
    regions = [row for row in index["regions"] if row["path"] == REGION]
    raw = outputs[REGION]
    if len(regions) != 1 or regions[0]["sha256"] != digest(raw):
        raise ValueError("Maior Domus lobby region pin differs")
    amended = overlay_region(raw, index["palette"], repaired=previous is not None)
    if previous is not None:
        return

    count = len(STACK_TAILS)
    palette_counts = summary["palette"]
    provisional = palette_counts["provisional"]
    bucket = "in_items_xml" if OLD_GROUND in declared else "appearance_only"
    if min(provisional["occurrences"], provisional[bucket]["occurrences"]) < count:
        raise ValueError(
            "Maior Domus lobby replacement exceeds provisional occurrences"
        )
    provisional["occurrences"] -= count
    provisional[bucket]["occurrences"] -= count
    palette_counts["families"]["item"]["occurrences"] += count
    summary["bytes_on_disk"] += len(amended) - len(raw)
    regions[0]["sha256"] = digest(amended)
    index["source"][PROVENANCE_KEY] = PROVENANCE
    summary["source"] = index["source"]
    outputs.update(
        {REGION: amended, INDEX: canonical(index), SUMMARY: canonical(summary)}
    )
