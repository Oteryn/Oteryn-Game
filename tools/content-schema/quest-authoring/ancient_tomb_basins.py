#!/usr/bin/env python3
"""Generate the Crystal 201189f8 coal-basin bindings from retained World placements."""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools/content-schema/world-authoring"))
from world_region_codec import decode_region

# movements_all_teleports_tombs_coal_basin.lua:1–24, both pinned donors.
ROUTES = (
    (9033, (33097, 32816, 13), (33093, 32824, 13), None),
    (9034, (33293, 32742, 13), (33299, 32742, 13), None),
    (9035, (33073, 32590, 13), (33080, 32588, 13), "diphtrahs_treasure"),
    (9036, (33240, 32856, 13), (33246, 32850, 13), "mahrdis_treasure"),
    (9037, (33276, 32553, 14), (33271, 32553, 14), None),
    (9038, (33234, 32692, 13), (33234, 32687, 13), None),
    (9039, (33135, 32683, 12), (33130, 32683, 12), None),
    (9040, (33162, 32831, 10), (33158, 32832, 10), None),
)
PREFIX = "oteryn:quest-progress/quest/u7_4/the_ancient_tombs/"
PLACEMENTS = ROOT / "content/world/placements"
QUEST = "oteryn:quest.the_ancient_tombs_quest"
CALLBACKS = ROOT / "content/quests/world-callbacks"


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n")


def generate_wall(palette):
    wall = position(33211, 32698, 13)
    landing = position(33211, 32699, 13)
    # Crystal identifies AID 10808. Canary names the exact ornament tiles.
    switches = [(33212, 32693, 2616), (33209, 32701, 2617)]
    region = PLACEMENTS / "region-z13-x129-y127.b3"
    _, _, _, sectors = decode_region(region.read_bytes())
    tiles = {(a, b): items for _, sector in sectors for a, b, _, _, _, items in sector}
    assert [palette[i]["source_item_id"] for i, _, _ in tiles[(33211, 32698)]] == [415, 1306]
    assert len(tiles[(33211, 32699)]) == 1
    callbacks = []
    for x, y, appearance in switches:
        (ordinal,) = [
            ordinal for ordinal, (i, _, _) in enumerate(entry for entry in tiles[(x, y)] if entry[1] == 0)
            if palette[i]["source_item_id"] == appearance
        ]
        callbacks.append({
            "key": f"oteryn:quest-callback/ancient-tombs-morguthis-wall-{appearance}",
            "quest": QUEST,
            "trigger": "use",
            "selector": {
                "position": None, "unique": None, "action": None, "appearance": None,
                "native": {"position": position(x, y, 13), "ordinal": ordinal, "appearance": appearance},
            },
            "lever": None,
            "reversible": True,
            "passages": [], "teleport": None, "storage": [], "offerings": [],
            "return_on_failure": False, "failure_message": None,
            "effects": {"scene": {
                "toggle_by_presence": True,
                "open": [{"position": wall, "remove": 1306, "create": None, "passable": None}],
                "close": [{"position": wall, "remove": None, "create": 1306, "passable": False}],
                "evacuate_close": [{"from": wall, "players_to": landing, "creatures_to": landing,
                                    "all": True}],
                "relocate_items_close": True,
            }},
            "sources": [
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ancient_tombs/action_morguthis_wall.lua:1-35",
                "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/scripts/quests/the_ancient_tombs/action_morguthis_wall.lua:35-37",
            ],
        })
    write_json(CALLBACKS / "ancient-tomb-wall.json", {"schema": 1, "callbacks": callbacks})


def position(x, y, z):
    return {"x": x, "y": y, "floor": -z}


def main():
    palette = json.loads((PLACEMENTS / "index.json").read_text())["palette"]
    effect_table = ROOT / "content/presentations/bindings/client-ids.json"
    effects = {
        row["source_member"]: row["client_id"]
        for row in json.loads(effect_table.read_text())["records"]
        if row["kind"] == "effect" and row["client_id"] is not None
    }
    rules = []
    for uid, (x, y, z), destination, mission in ROUTES:
        _, _, _, sectors = decode_region(
            (PLACEMENTS / f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3").read_bytes()
        )
        tiles = {(a, b): items for _, sector in sectors for a, b, _, _, _, items in sector}
        assert (x, y) in tiles and destination[:2] in tiles
        # The retained basin item has no donor UID. Its adjacent physical
        # placement and ordinal are stable independently of a bundle digest.
        (anchor,) = [
            (a, b, ordinal)
            for (a, b), items in tiles.items()
            if abs(x - a) + abs(y - b) == 1
            for ordinal, (index, _, _) in enumerate(i for i in items if i[1] == 0)
            if palette[index]["source_item_id"] == 2114
        ]
        a, b, ordinal = anchor
        progress = [{"track": PREFIX + "default_start", "value": 1}]
        if mission:
            progress.append({"track": PREFIX + mission, "value": 1, "at_most": 0})
        rules.append({
            "key": f"oteryn:quest-transition/ground-add/ancient-tombs-{uid}",
            "quest": QUEST,
            "anchor": position(a, b, z),
            "ordinal": ordinal,
            "appearance": 2114,
            "item": "oteryn:item.tibia.i3042",
            "recipient": position(x, y, z),
            "destination": position(*destination),
            "progress": progress,
            "burn_effect": effects["CONST_ME_HITBYFIRE"],
            "mismatch_effect": effects["CONST_ME_POFF"],
            "arrival_effect": effects["CONST_ME_TELEPORT"],
        })
    write_json(CALLBACKS / "ancient-tomb-basins.json", rules)
    generate_wall(palette)


if __name__ == "__main__":
    main()
