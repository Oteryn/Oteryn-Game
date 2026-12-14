"""Lower the qualified two-player Mortal Combat leg into the native quest owners."""

import argparse
import json
from pathlib import Path

from qengine_access import callback, position

ROOT = Path(__file__).resolve().parents[3]
QUEST = "the_new_frontier_quest"
TRACK = "oteryn:quest-progress/quest/u8_54/the_new_frontier/"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
SOURCE = "data-global/scripts/quests/the_new_frontier/"
DEATH = "oteryn:quest-transition/new-frontier/mortal-combat-won"
PAIRS = (
    ("baron_brute", "the_axeorcist"),
    ("menace", "fatality"),
    ("incineron", "coldheart"),
    ("dreadwing", "doomhowl"),
    ("haunter", "the_dreadorian"),
    ("rocko", "tremorak"),
    ("tirecz",),
)


def creature(key):
    return "oteryn:creature." + key


def wave(keys, placements):
    return [
        {"creature": creature(key), "position": position(*at)}
        for key, at in zip(keys, placements)
    ]


def outputs():
    arena = callback(
        "new-frontier-mortal-combat",
        QUEST,
        "use",
        SOURCE + "action_arena.lua:1-89",
        at=position(33079, 31014, 2),
        appearance=2773,
        encounter={
            "minimum_level": 1,
            "players": [
                {"from": position(33080, 31014, 2), "to": position(33059, 31032, 3)},
                {"from": position(33081, 31014, 2), "to": position(33057, 31034, 3)},
            ],
            "monsters": wave(PAIRS[0], ((33065, 31033, 3), (33066, 31037, 3))),
            "room_min": position(33053, 31024, 3),
            "room_max": position(33073, 31044, 3),
            "sequence": {
                "waves": [
                    {
                        "after_ms": index * 90_000,
                        "monsters": wave(keys, ((33065, 31035, 3), (33068, 31034, 3))),
                    }
                    for index, keys in enumerate(PAIRS[1:], 1)
                ],
                "timeout_ms": 30 * 60_000,
                "timeout_exit": position(33049, 31017, 2),
                "victory_exit": position(33062, 31029, 7),
                "death_transition": DEATH,
            },
        },
    )
    arena["sources"] = [
        CRYSTAL + SOURCE + "action_arena.lua:1-89",
        CRYSTAL + SOURCE + "creaturescripts_tirecz_kill.lua:19-38",
        "content/world/placements/region-z02-x129-y121.b3",
    ]
    approach = []
    for suffix, script, anchor, appearance, landing in (
        ("passage-to-strife", "zurak", (33158, 31225, 7), 8813, (33102, 31056, 7)),
        ("passage-to-zao", "zurak_arena", (33102, 31058, 7), 2110, (33158, 31227, 7)),
    ):
        route = callback(
            "new-frontier-" + suffix, QUEST, "use", "data-global/npc/" + script + ".lua:57-71",
            at=position(*anchor), appearance=appearance, teleport=position(*landing),
        )
        route["sources"] = [
            CRYSTAL + "data-global/npc/" + script + ".lua:57-71",
            "oteryn-authored:the-new-frontier/mortal-combat-dock-access",
        ]
        route["storage"] = [
            {"track": TRACK + "questline", "minimum": 15, "maximum": 27, "set": 15, "preserve": True}
        ]
        approach.append(route)
    door = callback(
        "new-frontier-arena-door", QUEST, "use", "data-global/npc/chrak.lua:83-87",
        at=position(33080, 31019, 2), appearance=9865, teleport=position(33080, 31018, 2),
    )
    door["sources"] = [
        CRYSTAL + "data-global/npc/chrak.lua:83-87",
        "content/world/placements/region-z02-x129-y121.b3",
    ]
    door["storage"] = [
        {"track": TRACK + "questline", "minimum": 15, "maximum": 25, "set": 15, "preserve": True},
        {"track": TRACK + "mission09_1", "minimum": -1, "maximum": 1, "set": 1},
    ]
    approach.append(door)
    death = {
        "creature": creature(PAIRS[-1][0]),
        "transition": DEATH,
        "define_transition": True,
        "encounter_only": True,
        "room": [33053, 31024, 33073, 31044, -3],
        "achievement": "oteryn:achievement/champion_of_chazorai",
        # The native settlement ends at 15. Allow that saved stage and the
        # donor's entry stage while preserving the existing settlement grant.
        "effects": [
            {
                "track": TRACK + "questline",
                "default": 0,
                "from": {"kind": "between", "value": 15, "maximum": 25},
                "set": 26,
            },
            {
                "track": TRACK + "mission09_1",
                "default": -1,
                "from": {"kind": "lt", "value": 3},
                "set": 2,
            },
        ],
        "sources": [CRYSTAL + SOURCE + "creaturescripts_tirecz_kill.lua:19-38"],
    }
    return {
        "world-callbacks": {"schema": 1, "callbacks": sorted([arena, *approach], key=lambda row: row["key"])},
        "native-death-bindings": {
            "schema": 1,
            "runtime_enabled": True,
            "quest": arena["quest"],
            "rules": [death],
            "tracks": [],
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for family, document in outputs().items():
        path = ROOT / "content/quests" / family / "the-new-frontier-arena.json"
        data = json.dumps(document, indent=2, ensure_ascii=False) + "\n"
        if args.check:
            if path.read_text() != data:
                raise SystemExit(f"{path} needs regeneration")
        else:
            path.write_text(data)
