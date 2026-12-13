#!/usr/bin/env python3
"""Materialize the Crystal offering actions against retained World placements."""

import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))

from world_region_codec import decode_region

PLACEMENTS = ROOT / "content/world/placements"
OUTPUT = ROOT / "content/quests/world-callbacks/nrwicked-minibosses.json"
SOURCE = (
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
    "data-global/scripts/quests/no_rest_for_the_wicked/miniboss.lua:3-61"
)
SITES = (
    ("gralvalon", 50055, (33809, 32295, 10), 49407, (33808, 32293, 10)),
    ("malvaroth", 50101, (33770, 32393, 8), 4403, (33768, 32391, 8)),
    ("twisterror", 50054, (33824, 32295, 9), 49407, (33825, 32294, 9)),
)


def position(cell):
    x, y, z = cell
    return dict(x=x, y=y, floor=-z)


def ordinal(palette, cell, appearance):
    x, y, z = cell
    region = PLACEMENTS / f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3"
    items = next(
        tile[5]
        for _, tiles in decode_region(region.read_bytes())[3]
        for tile in tiles
        if tile[:2] == (x, y)
    )
    top = [palette[index]["source_item_id"] for index, depth, _ in items if depth == 0]
    if top.count(appearance) != 1:
        raise ValueError(f"ambiguous offering placement {cell}")
    return top.index(appearance)


def records():
    palette = json.loads((PLACEMENTS / "index.json").read_bytes())["palette"]
    for boss, item, site, appearance, spawn in SITES:
        yield dict(
            key=f"oteryn:quest-callback/shared-offering/nrwicked/{boss}",
            quest="oteryn:quest.no_rest_for_the_wicked_quest",
            trigger="use",
            selector=dict(position=position(site), unique=None, action=None,
                          appearance=appearance, ordinal=ordinal(palette, site, appearance)),
            lever=None, reversible=False, passages=[], teleport=None, storage=[], offerings=[],
            return_on_failure=False,
            failure_message="You must wait before summoning this boss again.",
            requires_world_admission=True,
            item_on_target=dict(item=f"oteryn:item.tibia.i{item}", count=1,
                                replacement=None, target_replacement=None, selected_instance=True),
            effects=dict(encounter=dict(
                minimum_level=0, players=[],
                monsters=[dict(creature=f"oteryn:creature.{boss}", position=position(spawn))],
                room_min=position(spawn), room_max=position(spawn),
                timing=dict(spawn_after_ms=10000, reset_after_ms=3600000,
                            shared_offerings=dict(threshold=10, despawn_after_ms=600000)),
            )),
            sources=[SOURCE],
        )


if __name__ == "__main__":
    OUTPUT.write_text(json.dumps(dict(schema=1, callbacks=list(records())), indent=2) + "\n")
