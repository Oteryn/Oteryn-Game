"""Bind Crystal TileAction 50365 to the retained Oteryn placements."""

import argparse
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
import world_region_codec as codec

OUTPUT = ROOT / "content/quests/world-callbacks/troll-sabotage.json"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
QUEST = "oteryn:quest.troll_sabotage_quest"
TRACK = "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/jump_timer"


def position(x, y, z):
    return {"x": x, "y": y, "floor": -z}


def build():
    placements = ROOT / "content/world/placements"
    palette = json.loads((placements / "index.json").read_bytes())["palette"]
    jump = lambda y: position(33231, y, 2)
    # Lua's third argument is the entered position, its fourth the movement origin.
    # The ground is the startup TileAction target and has no AID in the native map.
    steps = (
        ("dive-north", position(33234, 31748, 7), 633, position(33247, 31771, 8)),
        ("dive-south", position(33234, 31749, 7), 633, position(33247, 31771, 8)),
        ("dive-deeper", position(33241, 31772, 8), 630, position(33228, 31771, 9)),
        ("jump-run-up", jump(31765), 7356, None),
        ("jump-north", jump(31762), 470, jump(31759)),
        ("jump-south", jump(31760), 470, jump(31763)),
    )
    callbacks = []
    for key, at, appearance, destination in steps:
        x, y, floor = at["x"], at["y"], at["floor"]
        path = placements / f"region-z{-floor:02}-x{x // 256:03}-y{y // 256:03}.b3"
        _, _, _, sectors = codec.decode_region(path.read_bytes())
        ground = [
            items[0] for _, tiles in sectors for tx, ty, _, _, _, items in tiles
            if (tx, ty) == (x, y) and items
        ]
        if len(ground) != 1 or palette[ground[0][0]]["source_item_id"] != appearance:
            raise ValueError(f"Changed Troll Sabotage placement at {at}")
        row = {
            "key": f"oteryn:quest-callback/troll-sabotage/{key}",
            "quest": QUEST,
            "trigger": "step_in",
            "selector": {
                "native": {"position": at, "ordinal": 0, "appearance": appearance}
            },
            "lever": None,
            "reversible": False,
            "passages": [],
            "teleport": destination,
            "storage": [],
            "offerings": [],
            "return_on_failure": destination is not None,
            "failure_message": None,
            "sources": [
                CRYSTAL + "scripts/quests/troll_sabotage/movements_teleport.lua:1-80",
                CRYSTAL + "startup/tables/tile.lua:2031-2042",
            ],
        }
        if key.startswith("dive-"):
            row["step_requirements"] = {"equipped": {
                "slot": "head",
                "items": [f"oteryn:item.tibia.i{id_}" for id_ in (5460, 11585, 13995)],
            }}
            row["effects"] = [{"position": destination, "effect": 53}]
        elif key == "jump-run-up":
            row["requires_world_admission"] = True
            row["state_operations"] = [{
                "track": TRACK,
                "from": {"kind": "elapsed_at_least", "seconds": 1},
                "effect": {"kind": "set_now"},
            }]
        else:
            # The mapped gap can only be approached from its two banks, including diagonals.
            approaches = (
                [position(33230, 31763, 2), jump(31763)] if key == "jump-north"
                else [jump(31759), position(33232, 31759, 2)]
            )
            row["step_requirements"] = {
                "previous_positions": approaches,
                "equipped": {"slot": "feet", "items": ["oteryn:item.tibia.i3079"]},
            }
            row["failure_message"] = "You don't dare jump over the gap."
            row["effects"] = [{"position": jump(y), "effect": 2} for y in (31762, 31761, 31760)]
            if key == "jump-north":
                # Donor expiry is inclusive: time <= run-up second + 1.
                row["state_ops"] = [{
                    "track": TRACK,
                    "from": {"kind": "elapsed_less_than", "seconds": 2},
                    "effect": {"kind": "add", "value": 0},
                }]
        callbacks.append(row)
    return {"schema": 1, "callbacks": sorted(callbacks, key=lambda row: row["key"])}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    payload = json.dumps(build(), indent=2) + "\n"
    if parser.parse_args().check:
        if OUTPUT.read_text() != payload:
            raise SystemExit(f"Regenerate {OUTPUT.relative_to(ROOT)}")
    else:
        OUTPUT.write_text(payload)
