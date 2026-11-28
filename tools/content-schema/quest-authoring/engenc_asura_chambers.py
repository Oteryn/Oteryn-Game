"""Emit owner-authored Asura encounter admission, bounded kills and personal doors."""

import copy
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "world-authoring"))
import world_region_codec as codec

INPUT = "tools/content-schema/quest-authoring/samples/engenc/asura-chambers.json"
BASE = "oteryn:quest-progress/engenc/asura"
HELD = "content/world/spawns/held-bosses.json"
GLOBAL = "https://tibia.fandom.com/index.php?curid=75336&oldid=1138350"
CHEST = [32952, 32676, 2]


def attach_chambers(document, root, *, include_finale):
    quest = document["quests"][0]
    rows = json.loads((root / INPUT).read_text())["chambers"]
    palette = json.loads((root / "content/world/placements/index.json").read_text())[
        "palette"
    ]
    regions = {}

    def pos(value):
        return {"x": value[0], "y": value[1], "floor": -value[2]}

    def selector(value):
        x, y, z = value
        region = f"content/world/placements/region-z{z:02}-x128-y127.b3"
        if region not in regions:
            regions[region] = {
                (t[0], t[1]): t
                for _, sector in codec.decode_region((root / region).read_bytes())[3]
                for t in sector
            }
            quest["sources"].append(region)
        tile = regions[region][x, y]
        ordinal = len(tile[5]) - 1
        appearance = palette[tile[5][ordinal][0]]["source_item_id"]
        return {
            "position": pos(value),
            "unique": None,
            "action": None,
            "appearance": appearance,
            "native": {
                "position": pos(value),
                "ordinal": ordinal,
                "appearance": appearance,
            },
        }

    def track(key, maximum):
        quest["tracks"].append(
            {"key": key, "initial": 0, "minimum": 0, "maximum": maximum}
        )

    def gate(key, value):
        return {
            "track": key,
            "minimum": value,
            "maximum": value,
            "set": value,
            "preserve": True,
        }

    def callback(key, point, storage):
        cb = copy.deepcopy(quest["stages"][0]["trigger"]["callback"])
        cb.update(
            key=key,
            trigger="use",
            selector=selector(point),
            storage=storage,
            sources=[INPUT, "authored per owner rule"],
        )
        return cb

    quest["sources"].append(INPUT)
    for number, chamber in enumerate(rows, 2):
        stage = chamber["stage"]
        count, entered, opened = (
            f"{BASE}/{stage}/{name}" for name in ["count", "entered", "opened"]
        )
        for key, maximum in [(count, 2), (entered, 1), (opened, 1)]:
            track(key, maximum)
        source = f"oteryn:quest-callback/engenc/asura/{stage}/entry"
        previous = (
            "oteryn:quest-progress/authored/asura_palace_quest/s1"
            if number == 2
            else f"{BASE}/s{number - 1}/opened"
        )
        admission = callback(
            source,
            chamber["entry"],
            [
                gate(previous, 1),
                {"track": entered, "minimum": 0, "maximum": 0, "set": 1},
            ],
        )
        admission["effects"] = {
            "transform": None,
            "facing": None,
            "magic": None,
            "encounter": {
                "minimum_level": 1,
                "players": [
                    {
                        "from": pos(chamber.get("staging", chamber["entry"])),
                        "to": pos(chamber["landing"]),
                    }
                ],
                "monsters": [
                    {"position": pos(p), "creature": chamber["creature"]}
                    for p in chamber["defenders"]
                ],
                "room_min": pos(chamber["room_min"]),
                "room_max": pos(chamber["room_max"]),
                "timing": None,
            },
        }
        door = callback(
            f"oteryn:quest-callback/engenc/asura/{stage}/door",
            chamber["door"],
            [
                gate(entered, 1),
                gate(count, 2),
                {"track": opened, "minimum": 0, "maximum": 0, "set": 1},
            ],
        )
        if door["selector"]["appearance"] != chamber["door_appearance"]:
            raise ValueError("Asura authored door changed")
        door["effects"] = {
            "transform": chamber["door_appearance"] + 1,
            "facing": None,
            "magic": None,
        }
        quest["stages"].extend(
            [
                {
                    "key": f"{stage}-entry",
                    "completes": False,
                    "trigger": {"kind": "map_use", "callback": admission},
                },
                {
                    "key": stage,
                    "completes": False,
                    "trigger": {
                        "kind": "kill",
                        "counter": {
                            "key": f"oteryn:quest-transition/native-kills/engenc-asura-{stage}",
                            "creature": chamber["creature"],
                            "track": count,
                            "gate": entered,
                            "gate_value": 1,
                            "maximum": 2,
                            "encounter_source": source,
                        },
                    },
                },
                {
                    "key": f"{stage}-door",
                    "completes": False,
                    "trigger": {"kind": "map_use", "callback": door},
                },
            ]
        )
    if include_finale:
        bind_finale(root, quest, pos, track, gate, callback)
    quest["sources"] = list(dict.fromkeys(quest["sources"]))
    return document


def bind_finale(root, quest, pos, track, gate, callback):
    creature = "oteryn:creature.the_flaming_orchid"
    held = [
        row["point"]["cell"]
        for row in json.loads((root / HELD).read_text())["records"]
        if row["point"]["creature"] == creature and row["reason"] == "encounter-bound"
    ]
    if held != [{"x": 32955, "y": 32679, "floor": 2}]:
        raise ValueError("The Flaming Orchid's held encounter placement changed")
    spawn = held[0]
    entered, count, claimed = (
        f"{BASE}/s5/entered", f"{BASE}/s5/count", f"{BASE}/s6/claimed"
    )
    for key in (entered, count, claimed):
        track(key, 1)
    entry = callback(
        "oteryn:quest-callback/engenc/asura/s5/entry",
        [32954, 32682, 2],
        [gate(f"{BASE}/s4/opened", 1),
         {"track": entered, "minimum": 0, "maximum": 0, "set": 1}],
    )
    entry["sources"].extend([HELD, GLOBAL])
    entry["effects"] = {
        "encounter": {
            "minimum_level": 1,
            "players": [{"from": pos([32954, 32682, 2]), "to": pos([32954, 32681, 2])}],
            "monsters": [{"position": pos([spawn[k] for k in ("x", "y", "floor")]),
                          "creature": creature}],
            "room_min": pos([32952, 32676, 2]),
            "room_max": pos([32958, 32681, 2]),
        }
    }
    claim = callback(
        "oteryn:quest-callback/engenc/asura/s6/treasure",
        CHEST,
        [gate(count, 1), {"track": claimed, "minimum": 0, "maximum": 0, "set": 1}],
    )
    if claim["selector"]["appearance"] != 5674:
        raise ValueError("Asura treasure chest placement changed")
    claim["sources"].append(GLOBAL)
    claim["completes"] = True
    claim["effects"] = {
        "item_reward": {"item": "oteryn:item.tibia.i3029", "count": 3,
                        "additional": [{"item": "oteryn:item.tibia.i3030", "count": 3}]}
    }
    quest["sources"].extend([GLOBAL, HELD])
    quest["stages"].extend([
        {"key": "s5-entry", "completes": False, "trigger": {"kind": "map_use", "callback": entry}},
        {"key": "s5", "completes": False, "trigger": {"kind": "kill", "counter": {
            "key": "oteryn:quest-transition/native-kills/engenc-asura-s5",
            "creature": creature, "track": count, "gate": entered, "gate_value": 1,
            "maximum": 1, "encounter_source": entry["key"],
        }}},
        {"key": "s6", "completes": True, "trigger": {"kind": "map_use", "callback": claim}},
    ])
