"""Generate the source finale callbacks from retained First Dragon placements."""

import argparse
from copy import deepcopy
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.the_first_dragon_quest"
PREFIX = "oteryn:quest-progress/quest/u11_02/the_first_dragon/"
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
WIKI = "https://tibia.fandom.com/wiki/The_First_Dragon_Quest/Spoiler?oldid=1054086"


def source(script, lines):
    return f"crystal:{REVISION}:data-global/scripts/quests/the_first_dragon/{script}.lua:{lines}"


def at(x, y, floor=-14):
    return {"x": x, "y": y, "floor": floor}


def item(number, count=1):
    return {"item": f"oteryn:item.tibia.i{number}", "count": count}


def creature(name):
    return f"oteryn:creature.{name}"


def monster(name, x, y):
    return {"creature": creature(name), "position": at(x, y)}


def callback(name, position, ordinal, appearance, sources):
    return {
        "key": f"oteryn:quest-callback/first-dragon-{name}",
        "quest": QUEST,
        "trigger": "use",
        "selector": {
            "position": position,
            "appearance": appearance,
            "native": {"position": position, "ordinal": ordinal, "appearance": appearance},
        },
        "reversible": False,
        "passages": [],
        "storage": [],
        "offerings": [],
        "return_on_failure": False,
        "sources": sources,
    }


def dead_explorer():
    # The book's mapper pin is the approach. The only Dead Explorer on this
    # floor in region-z09-x125-y125.b3 is one tile north, above two entries.
    explorer = callback("dead-explorer", at(32245, 32132, -9), 2, 21412, [
        f"crystal:{REVISION}:data/items/items.xml:42651-42653",
        f"crystal:{REVISION}:data/items/items.xml:47920-47923",
        WIKI,
        "https://tibia.fandom.com/wiki/Dead_Explorer",
        "https://tibia.fandom.com/wiki/Blurred_Transcript",
        "https://tibia.fandom.com/wiki/First_Dragon_(Book)",
    ])
    transcript = (
        'The First Dragon ... Many call it a myth, a legend, a fairy tale. And yet I was always'
        ' convinced that the stories could be true. I indeed believe there was once a powerful lone'
        ' dragon who was the first of all. He wandered our world thousands of years ago and then'
        ' disappeared. Was it Garsharak himself? Or was it his first child? Has this ancient creature'
        ' really left this world or is it still there, hiding somewhere, perhaps sleeping, perhaps'
        ' waiting? These questions preyed on my mind for many a year. Finally, when I joined the'
        ' Explorer Society, I decided to do my own research. I visited many libraries all over Tibia'
        ' and studied many books. I travelled to remote and dangerous places to do excavations. But I'
        ' never found the smallest hint that the First Dragon ever existed. I was ready to give up, I'
        ' just wanted to visit just one last site. And incredibly, I discovered something! An ancient'
        ' inscription, nearly invisible, buried in the walls of this small cave underneath Thais. I'
        ' uncovered it and began to translate the old runes which had been used centuries ago. Only'
        ' single fragments are still readable:\n"... First Dragon ... thousands ... ago. ... four'
        ' descendants ... different kinds of dragons. ... Gelidrazah, Taz... disappeared. ...'
        ' cemetery? Or ... Yal...? ... trials ... incitements in order to find the lairs of ..."\nIt is'
        ' very hard to translate the heavily weathered inscription. I feel I should hurry because more'
        " and more frequently I'm hearing scratching steps and a roaring from afar. There could be a"
        ' dragon living down here and that would be my perdition for sure.'
    )
    track = PREFIX + "transcript_claimed_at"
    explorer["requires_world_admission"] = True
    explorer["state_operations"] = [{
        "track": track,
        "from": {"kind": "new_annual_window", "start": [1, 1], "end": [1, 31]},
        "effect": {"kind": "set_now"},
    }]
    explorer["effects"] = {
        "item_reward": {**item(24873), "contents": [], "text": transcript},
        "item_reward_cycle": track,
    }
    return explorer


def descendant_portals():
    # The four gemstone objects are still present on both ends of the route.
    # Use their retained top-level ordinals because the donor UIDs were stripped.
    portals = [
        ("tazhadur", "dragon_counter", 200, 8649,
         (33234, 32276, -12, 1), (33234, 32278, -12),
         (32013, 32467, 1), (32015, 32466), (32018, 32465)),
        ("kalyassa", "chest_counter", 4, 8646,
         (33160, 31320, -5, 2), (33162, 31320, -5),
         (32076, 32457, 1), (32078, 32456), (32079, 32459)),
        ("zorvorax", "secrets_counter", 3, 8648,
         (33003, 31593, -11, 2), (33002, 31595, -11),
         (32006, 32395, 1), (32008, 32396), (32015, 32396)),
        ("gelidrazah_the_frozen", "gelidrazah_access", 1, 8647,
         (32276, 31367, -4, 1), (32278, 31367, -4),
         (32077, 32404, 1), (32076, 32402), (32078, 32400)),
    ]
    for name, progress, minimum, appearance, outside, return_to, inside, landing, boss in portals:
        x, y, floor, ordinal = outside
        entry = callback(name + "-entry", at(x, y, floor), ordinal, appearance,
                         [source("movements_entrance_teleport", "1-89")])
        entry["trigger"] = "step_in"
        entry["requires_world_admission"] = True
        entry["return_on_failure"] = True
        entry["storage"] = [
            {"track": PREFIX + "questline", "minimum": 1, "maximum": 1, "set": 1, "preserve": True},
            {"track": PREFIX + progress, "minimum": minimum, "maximum": 200, "set": minimum, "preserve": True},
        ]
        entry["state_ops"] = [{
            "track": PREFIX + name + "_entered_at",
            "from": {"kind": "elapsed_at_least", "seconds": 7200},
            "effect": {"kind": "set_now"},
        }]
        bx, by = boss
        entry["effects"] = {"encounter": {
            "minimum_level": 1,
            "players": [{"from": at(x, y, floor), "to": at(*landing, -8)}],
            "monsters": [{"creature": creature(name), "position": at(*boss, -8)}],
            "room_min": at(bx - 10, by - 10, -8),
            "room_max": at(bx + 10, by + 10, -8),
            "phase": {"wave_sequence": {"timeout_seconds": 1800, "exit": at(*return_to), "waves": []}},
        }}
        yield entry
        x, y, ordinal = inside
        exit_ = callback(name + "-return", at(x, y, -8), ordinal, appearance,
                         [source("movements_exit_teleport", "1-40")])
        exit_["trigger"] = "step_in"
        exit_["teleport"] = at(*return_to)
        yield exit_


def lair_access():
    altar = at(33047, 32712, -3)
    # Reuse distinct retained lava objects around the altar for item-on-target
    # actions. The central lava retains its independent bare-hand passage.
    for name, number, x, y, ordinal, appearance in [
        ("scale", 24939, 33046, 32712, 1, 25157),
        ("tooth", 24940, 33048, 32712, 1, 25158),
        ("horn", 24941, 33046, 32711, 2, 25166),
        ("bones", 24942, 33048, 32711, 2, 25166),
    ]:
        offer = callback("lair-offer-" + name, at(x, y, -3), ordinal, appearance,
                         [source("actions_sacrifice_items", "1-47")])
        offer["requires_world_admission"] = True
        offer["use_range"] = 2
        offer["item_on_target"] = {**item(number), "selected_instance": True}
        offer["storage"] = [
            {"track": PREFIX + name, "minimum": -1, "maximum": 0, "set": 1},
        ]
        offer["state_ops"] = [{
            "track": PREFIX + "access_cave",
            "from": {"kind": "between", "minimum": -1, "maximum": 3},
            "effect": {"kind": "add_at_least", "value": 1, "minimum": 1},
        }]
        yield offer
    for name, source_at, destination in [
        ("lair-enter", altar, at(31994, 32391, -9)),
        ("lair-leave", at(31994, 32390, -9), at(33047, 32713, -3)),
    ]:
        passage = callback(name, source_at, 1, 25160,
                           [source("actions_lair_entrance", "1-23")])
        passage["storage"] = [{
            "track": PREFIX + "access_cave",
            "minimum": 4, "maximum": 4, "set": 4, "read_only": True,
        }]
        passage["teleport"] = destination
        passage["effects"] = {"scripted_teleport": True}
        yield passage


def seasonal_passages():
    # The Mystic Flame UID is absent. Use the retained lair-side lava beside
    # its entry as the transition to Kizar, then retain the real butler portal.
    flame = callback("lair-to-kizar", at(31994, 32389, -9), 1, 25166,
                     [source("movements_last_teleport", "1-41"), WIKI])
    flame["storage"] = [{
        "track": PREFIX + "access_cave",
        "minimum": 4, "maximum": 4, "set": 4, "read_only": True,
    }]
    flame["teleport"] = at(33597, 30994)
    flame["effects"] = {"scripted_teleport": True}
    yield flame
    passage = callback("kizar-to-finale", at(33597, 30996), 1, 1949,
                       [source("movements_last_teleport", "1-41"), WIKI])
    passage["trigger"] = "step_in"
    passage["teleport"] = at(33585, 30990)
    yield passage


def trials():
    for name, x, y, appearance in [
        ("oasis", 33135, 32652, 4541),
        ("stone-circle", 32345, 31693, 3657),
        ("suntower", 32697, 31718, 6217),
    ]:
        visit = callback(name, at(x, y, -7), 1, appearance,
                         [source("movements_zorvorax_secrets", "1-43"), WIKI])
        visit["trigger"] = "step_in"
        visit["requires_world_admission"] = True
        visit["storage"] = [
            {"track": PREFIX + name, "minimum": -1, "maximum": 0, "set": 1},
        ]
        visit["state_ops"] = [count_track("secrets_counter", 3)]
        yield visit

    # Wiki cells disambiguate the donor reward list after the map stripped UIDs.
    for x, y, floor, ordinal, appearance, reward, count in [
        (32647, 32091, -8, 1, 24875, 3026, 2),
        (32577, 31896, -7, 3, 24877, 9058, 1),
        (32171, 32974, -7, 1, 24875, 3010, 1),
        (33016, 32614, -6, 2, 24875, 3039, 1),
        (32809, 32546, -6, 1, 24877, 281, 1),
        (33224, 31647, -7, 2, 24875, 3037, 1),
        (32808, 31580, -3, 1, 24875, 16120, 1),
        (32960, 31461, -3, 1, 24877, 3038, 1),
        (33340, 31411, -7, 2, 24875, 282, 1),
        (32046, 32894, -10, 2, 24877, 16119, 1),
        (32242, 31390, -5, 1, 24877, 3028, 2),
        (33055, 32393, -10, 3, 24880, 22193, 3),
        (33613, 31811, -9, 2, 24875, 16121, 1),
        (33677, 31753, -6, 2, 24880, 22194, 3),
        (32701, 31458, -5, 2, 24875, 3034, 3),
        (32873, 32900, -9, 1, 24875, 3027, 3),
        (32765, 31019, -9, 1, 24877, 3040, 2),
        (32208, 31849, -10, 2, 24875, 3035, 3),
        (33260, 32228, -10, 2, 24875, 16122, 2),
        (32024, 32602, -10, 1, 24875, 16126, 2),
    ]:
        key = f"treasure-{x}-{y}"
        chest = callback(key, at(x, y, floor), ordinal, appearance,
                         [source("actions_treasure_chest", "1-112"), WIKI])
        chest["requires_world_admission"] = True
        chest["storage"] = [
            {"track": PREFIX + key, "minimum": -1, "maximum": 0, "set": 1},
        ]
        chest["storage"].append({
            "track": PREFIX + "chest_counter", "minimum": 0, "maximum": 18,
            "set": 1, "increment": True,
        })
        chest["effects"] = {"item_reward": {**item(reward, count), "contents": []}}
        yield chest
        final = deepcopy(chest)
        final["key"] += "-twentieth"
        final["storage"][-1] = {
            "track": PREFIX + "chest_counter", "minimum": 19, "maximum": 19, "set": 20,
        }
        final["achievements"] = ["oteryn:achievement/treasure_hunter"]
        yield final


def count_track(name, maximum):
    return {
        "track": PREFIX + name,
        "from": {"kind": "between", "minimum": -1, "maximum": maximum - 1},
        "effect": {"kind": "add_at_least", "value": 1, "minimum": 1},
    }


def dragon_kill_rule():
    return {
        "creature": creature("dragon"),
        "define_transition": True,
        "effects": [
            {"default": -1, "from": {"kind": "lt", "value": 200}, "add": 1,
             "track": PREFIX + "dragon_counter"},
            {"default": 0, "from": {"kind": "eq", "value": 1}, "add": 0,
             "track": PREFIX + "questline"},
        ],
        "epoch_tracks": [PREFIX + "questline"],
        "room": None,
        "top_damage_party": True,
        "transition": "oteryn:quest-transition/first-dragon/power",
        "sources": [source("creaturescripts_kill_dragon", "1-13")],
    }


def build():
    entry = callback("source-finale", at(33583, 30992), 3, 8911, [
        source("actions_lever", "1-51"),
        source("creaturescripts_death_somewhat_beatable", "3-22"),
        source("creaturescripts_death_dragon_essence", "3-13"),
        source("movements_heaven_blossom", "1-19"),
    ])
    entry["requires_premium"] = True
    entry["requires_world_admission"] = True
    # Use the retained final arena for the preliminary waves. The selected activity
    # uses a separate instance and remains unchanged.
    entry["state_ops"] = [{
        "track": PREFIX + "source_finale_entered_at",
        "from": {"kind": "elapsed_at_least", "seconds": 20 * 3600},
        "effect": {"kind": "set_now"},
    }, {
        "track": PREFIX + "source_event_calendar",
        "from": {"kind": "in_annual_window", "start": [1, 14], "end": [2, 12]},
        "effect": {"kind": "add", "value": 0},
    }]
    entry["storage"] = [{
        "track": PREFIX + "questline",
        "minimum": 1, "maximum": 1, "set": 1, "preserve": True,
    }]
    entry["effects"] = {"encounter": {
        "minimum_level": 40,
        "players": [
            {"from": at(x, y), "to": at(33621, 31023)}
            for y in range(30993, 30998) for x in range(33582, 33585)
        ],
        "room_min": at(33603, 31009),
        "room_max": at(33631, 31037),
        "monsters": [monster("fallen_challenger", x, y) for x, y in [
            (33613, 31019), (33617, 31019), (33621, 31019),
            (33613, 31026), (33621, 31026),
        ]],
        "phase": {"wave_sequence": {
            "timeout_seconds": 1200, "exit": at(33597, 30994), "waves": [
            {"monsters": [monster("spirit_of_fertility", 33617, 31022)],
             "morph": {"creature": creature("angry_plant"), "tile": at(33608, 31022),
                       "appearance": 3657}},
            {"monsters": [monster("somewhat_beatable", x, y) for x, y in [
                (33613, 31019), (33617, 31019), (33621, 31019),
                (33613, 31026), (33621, 31026),
            ]]},
            {"linked_health": True, "monsters": [
                monster("dragon_essence", x, y)
                for y in (31019, 31026) for x in (33613, 33617, 33621)
            ]},
            {"monsters": [monster("the_first_dragon", 33617, 31023)]},
        ]}},
    }}
    callbacks = [dead_explorer(), *descendant_portals(), *lair_access(), *seasonal_passages(), *trials(), entry]

    # The donor UIDs are stripped in the retained map. Use the three
    # existing reward alcove objects in west-to-east UID order.
    backpack = item(2854)
    backpack["contents"] = [
        item(number, count) for number, count in [
            (24390, 1), (11658, 1), (21801, 2), (9660, 2), (22721, 3),
            (3041, 1), (3037, 1), (3039, 1), (5954, 2), (21194, 2),
            (23508, 2), (10420, 2), (11703, 2), (14012, 2), (9665, 2), (10304, 2),
        ]
    ]
    for name, x, appearance, reward, when in [
        ("mask", 33616, 2478, item(25088), {"kind": "elapsed_at_least", "seconds": 432000}),
        ("backpack", 33617, 24863, backpack, {"kind": "elapsed_at_least", "seconds": 365 * 24 * 60 * 60}),
        ("feathers", 33618, 2478, item(25089, 3), {"kind": "elapsed_at_least", "seconds": 86400}),
    ]:
        claim = callback(name, at(x, 31015, -13), 2, appearance, [source("actions_rewards", "1-80"), WIKI])
        track = PREFIX + "reward_" + name + "_claimed_at"
        claim["requires_world_admission"] = True
        claim["storage"] = [{
            "track": PREFIX + "feathers",
            "minimum": 2, "maximum": 2, "set": 2, "preserve": True,
        }]
        claim["state_ops"] = [{"track": track, "from": when, "effect": {"kind": "set_now"}}]
        if name == "backpack":
            claim["state_ops"].append(entry["state_ops"][1])
        claim["effects"] = {"item_reward": {"contents": [], **reward}, "item_reward_cycle": track}
        callbacks.append(claim)

    victory = {
        "creature": creature("the_first_dragon"),
        "define_transition": True,
        "effects": [{"default": -1, "from": {"kind": "any"}, "raise_to": 1, "track": PREFIX + "feathers"}],
        "room": [33603, 31009, 33631, 31037, -14],
        "reward_destination": at(33617, 31020, -13),
        "transition": "oteryn:quest-transition/first-dragon/source-victory",
        "sources": [source("creaturescripts_death_first_dragon", "21-30")],
    }
    return {
        "content/quests/world-callbacks/the-first-dragon.json": {"schema": 1, "callbacks": callbacks},
        "content/quests/native-death-bindings/the-first-dragon.json": {
            "schema": 1, "runtime_enabled": True, "quest": QUEST, "rules": [dragon_kill_rule(), victory], "tracks": [],
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for path, document in build().items():
        target = ROOT / path
        payload = json.dumps(document, indent=2, sort_keys=True) + "\n"
        if args.check:
            if target.read_text() != payload:
                raise SystemExit(f"Stale First Dragon content at {path}")
        else:
            target.write_text(payload)
