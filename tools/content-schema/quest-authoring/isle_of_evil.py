#!/usr/bin/env python3
"""Generate the Isle of Evil corpse rewards and the final royal hand-in from Crystal."""

import argparse
import hashlib
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PIN = "201189f871d23597b82caf88fd611454a2ddefb8"
QUEST = "oteryn:quest.the_isle_of_evil_quest"
PREFIX = "oteryn:quest-progress/crystalserver/quest/u8_5/the_isle_of_evil/"
KV = "oteryn:quest-progress/crystalserver/kv/the-isle-of-evil/"
CORPSES = "scripts/quests/the_isle_of_evil_quest/actions_corpse_bosses.lua"


def source(path, lines):
    return f"crystal:{PIN}:data-global/{path}:{lines}"


def reward(item):
    return {"item": f"oteryn:item.tibia.i{item}", "count": 1, "contents": []}


def storage(track, before, after):
    return {"track": track, "minimum": before, "maximum": before, "set": after}


def callback(key, changes, reply, evidence, *, experience=None, **fields):
    return {
        "key": f"oteryn:quest-reward/isle-of-evil/{key}",
        "quest": QUEST,
        "npc": "",
        "keywords": [],
        "topic": 0,
        "next_topic": 0,
        "storage": changes,
        "take": [],
        "give": None,
        "outfit": None,
        "achievement": None,
        **({"experience": experience} if experience is not None else {}),
        "reply": reply,
        "sources": evidence if isinstance(evidence, list) else [evidence],
    } | fields


def generate(corpse_script, king_script):
    corpses = re.findall(
        r'\[(\d+)\] = \{\s*kv = "([a-z-]+)-reward",\s*rewards = \{ ([\d, ]+) \}',
        corpse_script,
    )
    if len(corpses) != 6:
        raise ValueError("Expected the six Crystal Isle of Evil corpses")
    claim_source = source(CORPSES, "4-71")
    count = KV + "corpse-claims"
    keys = [count, *(KV + name + "-reward" for _, name, _ in corpses)]
    tracks = [
        {
            "key": key,
            "quest": QUEST,
            "initial": 0,
            "min": 0,
            "max": len(corpses) if key == count else 1,
            "writable": True,
            "sources": [claim_source],
        }
        for key in keys
    ]
    tracks.append(
        {
            "key": KV + "mission04-mustpay",
            "quest": QUEST,
            "initial": 0,
            "min": 0,
            "max": 1,
            "writable": True,
            "sources": [
                source(
                    "scripts/quests/the_isle_of_evil_quest/actions_heated_worm_punisher.lua",
                    "52-58",
                )
            ],
        }
    )
    tracks.append(
        {
            "key": KV + "rapanaio-travel",
            "quest": QUEST,
            "initial": 0,
            "min": 0,
            "max": 1,
            "writable": True,
            "sources": [source("npc/rapanaio_isle_of_evil.lua", "83-89")],
        }
    )
    reply = re.search(r'player:say\("([^"]+)", TALKTYPE_MONSTER_SAY\)', corpse_script)[
        1
    ]
    callbacks = []
    for _, name, items in corpses:
        first, *alternatives = list(map(int, items.split(", ")))
        for last in (False, True):
            mission = storage(PREFIX + "mission07", 1, 2 if last else 1)
            if not last:
                mission["preserve"] = True
            minimum = len(corpses) - 1 if last else 0
            maximum = len(corpses) - (1 if last else 2)
            callbacks.append(
                callback(
                    name + ("-last" if last else ""),
                    [storage(KV + name + "-reward", 0, 1), mission],
                    [reply],
                    claim_source,
                    give=reward(first),
                    weighted_rewards=[
                        {
                            "chance": 100 // (len(alternatives) + 1),
                            "reward": reward(item),
                        }
                        for item in alternatives
                    ],
                    fresh_corpse=True,
                    creature_target="oteryn:creature." + name.replace("-", "_"),
                    magic_effects=[{"effect": "CONST_ME_MAGIC_BLUE"}],
                    state_ops=[
                        dict(
                            track=count,
                            **{
                                "from": {
                                    "kind": "between",
                                    "minimum": minimum,
                                    "maximum": maximum,
                                }
                            },
                            effect={"kind": "add", "value": 1},
                        )
                    ],
                )
            )
    king_block = king_script.split("-- The Isle of Evil", 1)[1].split(
        "local function", 1
    )[0]
    message = re.search(
        r"npcHandler:say\(\{(.*?)\}, npc, creature\)", king_block, re.DOTALL
    )[1]
    doll = int(re.search(r"player:addItem\((\d+), 1\)", king_block)[1])
    callbacks.append(
        callback(
            "royal-hand-in",
            [
                storage(PREFIX + "questline", 15, 16),
                storage(PREFIX + "mission07", 3, 4),
            ],
            re.findall(r'"([^"]+)"', message),
            [
                source("npc/king_tibianus.lua", "219-231"),
                "tibiawiki-fandom:The Isle of Evil Quest/Spoiler:2021-06-13:Mission 7",
            ],
            npc="oteryn:npc.king_tibianus",
            keywords=["fan club membership card"],
            give=reward(doll),
            achievement="oteryn:achievement/king_tibianus_fan",
            experience=6666,
            completes=True,
        )
    )
    return {
        "schema": 1,
        "tracks": tracks,
        "callbacks": sorted(callbacks, key=lambda row: row["key"]),
    }


def npc_program(boat, island, rapanaio, scutty):
    dialogue = json.loads(
        (ROOT / "content/dialogues/quests/isle-of-evil.json").read_text()
    )
    quest = json.loads((ROOT / "content/quests/isle-of-evil.json").read_text())
    rules = []
    island_npc = "rapanaio_isle_of_evil"
    boat_npc = "rapanaio_boat"

    def effect(kind, **fields):
        return dict(kind=kind, **fields)

    def guard(track, value):
        return effect("storage", track=track, op="eq", value=value)

    def rule(npc, keyword, name, topic, line, effects, guards=(), reply=None):
        rules.append(
            {
                "key": f"oteryn:quest-npc/isle-of-evil/{npc}/{name}",
                "quest": QUEST,
                "npc": "oteryn:npc." + npc,
                "trigger": "say",
                "keywords": [keyword],
                "topics": [topic],
                "guards": list(guards),
                "effects": effects,
                "reply": reply
                if reply is not None
                else dialogue["replies"][f"{npc}:{line}"]["lines"],
                "sources": [source(f"npc/{npc}.lua", line)],
            }
        )

    def teleport(script, constant):
        x, y, z = map(
            int,
            re.search(
                rf"{constant} = Position\((\d+), (\d+), (\d+)\)", script
            ).groups(),
        )
        return [
            effect("teleport", position={"x": x, "y": y, "floor": -z}),
            effect("magic_effect", effect="CONST_ME_TELEPORT"),
        ]

    def topic(value):
        return effect("set_topic", value=value)

    def write(suffix, value):
        return effect("set", track=PREFIX + suffix, value=value)

    depart = [
        write("mission06", 2),
        write("questline", 13),
        *teleport(boat, "ISLE_DESTINATION"),
        topic(0),
    ]
    rule(
        boat_npc,
        "mission",
        "offer-crossing",
        0,
        94,
        [topic(1)],
        [guard(PREFIX + "mission06", 1)],
    )
    for previous, line in enumerate((104, 110, 116, 119, 122, 125, 128), 1):
        rule(
            boat_npc,
            "yes",
            f"confirm-{previous}",
            previous,
            line,
            [topic(previous + 1)],
        )
    rule(
        boat_npc,
        "yes",
        "crossing",
        8,
        131,
        depart,
        [guard(PREFIX + "questline", 12), guard(PREFIX + "mission06", 1)],
        [
            re.search(
                r'npcHandler:say\("([^"]+)", npc, creature\)',
                boat.split("== 8 then", 1)[1],
            )[1]
        ],
    )
    for previous in range(1, 9):
        rule(boat_npc, "no", f"decline-{previous}", previous, 146, [topic(0)])

    rule(
        island_npc,
        "mission",
        "start-final-mission",
        0,
        85,
        [
            write("mission07", 1),
            write("questline", 14),
            effect("set", track=KV + "rapanaio-travel", value=1),
            topic(0),
        ],
        [guard(PREFIX + "questline", 13)],
    )
    rule(
        island_npc,
        "mission",
        "mission-in-progress",
        0,
        91,
        [],
        [guard(PREFIX + "questline", 14), guard(PREFIX + "mission07", 1)],
    )
    rule(
        island_npc,
        "mission",
        "report-victory",
        0,
        94,
        [write("mission07", 3), write("questline", 15), topic(1)],
        [guard(PREFIX + "questline", 14), guard(PREFIX + "mission07", 2)],
    )
    for previous in (0, 1):
        rule(
            island_npc,
            "back",
            f"offer-return-{previous}",
            previous,
            106,
            [topic(2)],
            [guard(PREFIX + "questline", 15)],
        )
    rule(
        island_npc,
        "yes",
        "return",
        2,
        112,
        [*teleport(island, "BACK_POSITION"), topic(0)],
        [guard(PREFIX + "questline", 15)],
        [
            re.search(
                r'npcHandler:say\("([^"]+)", npc, creature\)',
                island.split("npcHandler:getTopic(playerId) == 2 then", 1)[1],
            )[1]
        ],
    )

    def speech(script, line):
        text = "\n".join(script.splitlines()[line - 1 :])
        quoted = re.match(
            r"npcHandler:say\((.*?)\s*, npc, creature\)", text.strip(), re.DOTALL
        )[1]
        return re.findall(r'"([^"]+)"', quoted)

    def item_effect(kind, item, count=1, subtype=None):
        fields = {"item": f"oteryn:item.tibia.i{item}", "count": count}
        if subtype is not None:
            fields["subtype"] = subtype
        return effect(kind, **fields)

    rule(
        "rapanaio",
        "yes",
        "issue-rod",
        8,
        190,
        [
            write("questline", 2),
            write("mission01", 1),
            item_effect("give_item", 9306),
            topic(0),
        ],
        [guard(PREFIX + "questline", 1)],
        speech(rapanaio, 190),
    )
    for previous, stage, mission, item, count, subtype, line in (
        (9, 2, "mission01", 9307, 1, None, 197),
        (10, 4, "mission02", 2874, 10, 13, 208),
        (11, 6, "mission03", 2874, 1, 14, 222),
        (12, 8, "mission04", 9390, 1, None, 237),
        (13, 10, "mission05", 9308, 1, None, 248),
    ):
        rule(
            "rapanaio",
            "yes",
            "deliver-" + mission,
            previous,
            line,
            [
                item_effect("take_item", item, count, subtype),
                write("questline", stage + 1),
                write(mission, {"mission04": 5, "mission05": 3}.get(mission, 2)),
                topic(0),
            ],
            [guard(PREFIX + "questline", stage)],
            speech(rapanaio, line),
        )
        rules[-1]["inventory_failure_reply"] = [
            "Come back after finishing your mission."
            if previous == 9
            else "You dont have what I ask for."
        ]

    rule(
        "scutty",
        "yes",
        "issue-worm-punisher",
        2,
        109,
        [
            write("mission04", 2),
            write("door_04", 1),
            item_effect("give_item", 9234),
            topic(0),
        ],
        [guard(PREFIX + "mission04", 1)],
        speech(scutty, 109),
    )
    rule(
        "scutty",
        "mission",
        "give-machine",
        0,
        90,
        [write("mission04", 4), item_effect("give_item", 9390), topic(0)],
        [guard(PREFIX + "mission04", 3)],
        speech(scutty, 90),
    )
    rule(
        "scutty",
        "yes",
        "pay-worm-compensation",
        3,
        118,
        [
            effect("take_money", amount=500),
            effect("set", track=KV + "mission04-mustpay", value=0),
            topic(0),
        ],
        [guard(PREFIX + "mission04", 2), guard(KV + "mission04-mustpay", 1)],
        speech(scutty, 118),
    )
    rules[-1]["inventory_failure_reply"] = ["You don't even have 500 gold on you..."]

    sources = [
        {
            "path": f"data-global/npc/{npc}.lua",
            "sha256": hashlib.sha256(script.encode()).hexdigest(),
            "revision": PIN,
        }
        for npc, script in (
            (boat_npc, boat),
            (island_npc, island),
            ("rapanaio", rapanaio),
            ("scutty", scutty),
        )
    ]

    def track_source(key):
        if key.endswith(("mission06", "questline")):
            return source("npc/rapanaio_boat.lua", "130-136")
        if key.endswith(("mission07", "rapanaio-travel")):
            return source("npc/rapanaio_isle_of_evil.lua", "83-100")
        if key.endswith(("door_04", "mission04-mustpay")):
            return source("npc/scutty.lua", "108-118")
        return source("npc/rapanaio.lua", "190-254")

    tracks = [
        {
            "key": t["key"],
            "quest": QUEST,
            "initial": t["initial"],
            "min": t["min"],
            "max": t["max"],
            "sources": [track_source(t["key"])],
        }
        for t in quest["tracks"]
        if t["key"]
        in {
            PREFIX + k
            for k in ("questline", "door_04", *(f"mission0{i}" for i in range(1, 8)))
        }
        or t["key"] in {KV + "rapanaio-travel", KV + "mission04-mustpay"}
    ]
    return {
        "schema": 1,
        "quest": QUEST,
        "tracks": tracks,
        "rules": rules,
        "source_files": sources,
    }


def world_program():
    scripts = "scripts/quests/the_isle_of_evil_quest/"
    mission = PREFIX + "mission04"
    heated_at = KV + "mission04-heated-at"
    must_pay = KV + "mission04-mustpay"
    count = KV + "mission04-wormcount"

    def position(x, y, floor):
        return {"x": x, "y": y, "floor": floor}

    def world(name, where, appearance, cite, **fields):
        return {
            "key": f"oteryn:quest-callback/isle-of-evil/{name}",
            "quest": QUEST,
            "trigger": "use",
            "selector": {
                "position": where,
                "unique": None,
                "action": None,
                "appearance": appearance,
            },
            "lever": None,
            "reversible": False,
            "passages": [],
            "teleport": None,
            "storage": [],
            "offerings": [],
            "return_on_failure": False,
            "failure_message": None,
            "sources": [source(*cite)] if isinstance(cite, tuple) else cite,
        } | fields

    def tool(item, *, replacement=None, reusable=False):
        return {
            "item": f"oteryn:item.tibia.i{item}",
            "count": 1,
            "selected_instance": True,
            "replacement": None
            if replacement is None
            else f"oteryn:item.tibia.i{replacement}",
            "target_replacement": None,
            "reusable": reusable,
        }

    def preserve(track, value):
        return storage(track, value, value) | {"preserve": True}

    heat_script = "actions_heat_worm_punisher.lua"
    worm_script = "actions_heated_worm_punisher.lua"
    heated = dict(
        track=heated_at, **{"from": {"kind": "any"}}, effect={"kind": "set_now"}
    )
    # Crystal items.xml:24803-24808. Reheating the carried form also supports
    # retained items whose ordinary temporal display did not cool.
    still_hot = dict(
        track=heated_at,
        **{"from": {"kind": "elapsed_less_than", "seconds": 10}},
        effect={"kind": "add", "value": 0},
    )
    crucible = position(32581, 31941, -12)
    result = [
        world(
            "heat-hammer",
            crucible,
            9242,
            (scripts + heat_script, "10-21"),
            requires_world_admission=True,
            storage=[preserve(mission, 2)],
            item_on_target=tool(9234, replacement=9201)
            | {"alternatives": ["oteryn:item.tibia.i9201"]},
            state_ops=[heated],
            success_message="You've heated up the hammer for a short while.",
        ),
        world(
            "kennel-drilling-worm",
            position(32576, 31935, -12),
            9195,
            (scripts + worm_script, "52-58"),
            requires_world_admission=True,
            storage=[
                preserve(mission, 2),
                storage(must_pay, 0, 1),
                storage(count, 0, 0) | {"maximum": 5},
            ],
            track_initials={count: 0},
            item_on_target=tool(9201, reusable=True),
            state_ops=[still_hot],
            success_message="Oh no! You have hit one of Scutty's precious drilling worms!",
        ),
        world(
            "tower-lever",
            position(32756, 31469, -6),
            None,
            (scripts + "actions_lever_teleport.lua", "3-19"),
            lever=[2772, 2773],
            reversible=True,
            teleport=position(32755, 31469, -7),
            success_message="What a cunning and devious death trap! Rapanaio has not warned you about mastermind from nothing!",
        ),
    ]
    for suffix, guards in (
        ("mission", [preserve(PREFIX + "mission07", 1) | {"maximum": 4}]),
        (
            "returning",
            [preserve(PREFIX + "mission07", 0), preserve(KV + "rapanaio-travel", 1)],
        ),
    ):
        exit_ship = world(
            "ship-exit-" + suffix,
            position(32671, 31454, -6),
            None,
            (scripts + "movements_isle_enter.lua", "4-24"),
            trigger="step_in",
            storage=guards,
            return_on_failure=True,
            success_message="You hear evil laughter from afar.",
            failure_message="You better talk to Rapanaio before leave the safety of the ship!",
        )
        exit_ship["selector"]["position_aliases"] = [position(32671, 31455, -6)]
        result.append(exit_ship)
    # The west room has one box. Crystal's written form of old paper is 8748.
    book_track = KV + "isle-of-evil-book"
    book = world(
        "book-box",
        position(32674, 31989, -14),
        2469,
        [
            "tibiawiki-fandom:The Isle of Evil Quest/Spoiler:2021-06-13:Method",
            "tibiawiki-fandom:Isle of Evil (Book):2023-07-28",
            "tibiawiki-fandom:Old Piece of Paper:2023-07-16",
            f"crystal:{PIN}:data/items/items.xml:5015-5019,23377-23382",
            "content/world/placements/region-z14-x127-y124.b3:32674,31989,14:1",
        ],
        requires_world_admission=True,
        storage=[
            preserve(PREFIX + "questline", 1) | {"maximum": 16},
            storage(book_track, 0, 1),
        ],
        track_initials={book_track: 0},
        item_reward=reward(8748) | {
            "text": (
                "Eventually we reached an island that was thoroughly evil. It took all our courage and "
                "bravery to make our way through the dangerous territory to the dominating structure of "
                "the evil tower that loomed over the whole isle. We were well aware that the master of "
                "that tower had to be the epitome of evil and we had to enter his tower, regardless of "
                "the dangers involved. Only few had ever reached the isle and none of them had ever "
                "returned to tell the tale. But we were there and knew that it was our destiny to face "
                "the master of the isle. Retreat was not an option. We braved all the dangers that the "
                "isle seemed to throw against us and finally stood in front of the tower. Who would carry "
                "on our work if we failed? We knew if we did not stop the master of this isle, it might "
                "take decades until somebody else would find this isle and then it might be too late to "
                "stop the fiendish plot that threatened the whole world."
            )
        },
    )
    book["selector"]["ordinal"] = 1
    result.append(book)
    # Crystal chest.lua:3158-3165 gives z=110. The retained chest with its
    # exact x, y and appearance is on floor 10.
    chest_track = KV + "nautical-map"
    chest = world(
        "nautical-map-chest",
        position(32576, 31572, -10),
        2473,
        ("startup/tables/chest.lua", "3158-3165"),
        requires_world_admission=True,
        storage=[preserve(PREFIX + "mission05", 2), storage(chest_track, 0, 1)],
        track_initials={chest_track: 0},
        item_reward=reward(9308),
    )
    chest["selector"]["ordinal"] = 3
    result.append(chest)
    # The retained kennel has the stone-pile phases. Crystal items.xml:24769-24786
    # associates 9194 with the next carrion phase and 9195 with the drilling phase.
    for i, (x, y) in enumerate(
        (
            (32574, 31929),
            (32577, 31931),
            (32585, 31931),
            (32579, 31933),
            (32578, 31936),
        ),
        1,
    ):
        for last in (False, True):
            progress = (
                storage(count, 5, 0)
                if last
                else (storage(count, 0, 5) | {"maximum": 4, "add": 1})
            )
            result.append(
                world(
                    f"kennel-carrion-{i}" + ("-last" if last else ""),
                    position(x, y, -12),
                    9194,
                    (scripts + worm_script, "22-48"),
                    requires_world_admission=True,
                    storage=[
                        storage(mission, 2, 3) if last else preserve(mission, 2),
                        preserve(must_pay, 0),
                        progress,
                    ],
                    track_initials={count: 0},
                    item_on_target=tool(9201, reusable=True),
                    activation={
                        "track": count,
                        "minimum": 5 if last else 0,
                        "maximum": 5 if last else 4,
                    },
                    state_ops=[still_hot],
                    achievements=["oteryn:achievement/worm_whacker"] if last else [],
                    success_message=(
                        "You've got him! That was the last one you had to scare off. Report to Scutty about the worms."
                        if last
                        else "You've got him! That will teach the beast a lesson!"
                    ),
                )
            )
    return {"schema": 1, "callbacks": sorted(result, key=lambda row: row["key"])}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("corpse_script", type=Path)
    parser.add_argument("king_script", type=Path)
    parser.add_argument("boat_script", type=Path)
    parser.add_argument("island_script", type=Path)
    parser.add_argument("rapanaio_script", type=Path)
    parser.add_argument("scutty_script", type=Path)
    args = parser.parse_args()
    generated = generate(args.corpse_script.read_text(), args.king_script.read_text())
    (ROOT / "content/quests/npc-callbacks/isle-of-evil.json").write_text(
        json.dumps(generated, indent=2, ensure_ascii=False) + "\n"
    )

    travel = npc_program(
        args.boat_script.read_text(),
        args.island_script.read_text(),
        args.rapanaio_script.read_text(),
        args.scutty_script.read_text(),
    )
    (ROOT / "content/dialogues/quest-rules-supplemental/isle-of-evil.json").write_text(
        json.dumps(travel, indent=2, ensure_ascii=False) + "\n"
    )

    (ROOT / "content/quests/world-callbacks/isle-of-evil.json").write_text(
        json.dumps(world_program(), indent=2, ensure_ascii=False) + "\n"
    )
