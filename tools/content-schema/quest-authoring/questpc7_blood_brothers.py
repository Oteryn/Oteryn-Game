"""Materialize the source-qualified Blood Brothers world callbacks."""
import hashlib
import json
import sys

QUEST = "oteryn:quest.blood_brothers_quest"
PREFIX = "oteryn:quest-progress/"
SOURCE = "data-global/scripts/quests/blood_brothers_quest/"


def position(x, y, z):
    return {"x": x, "y": y, "floor": -z}


def item(number):
    return f"oteryn:item.tibia.i{number}"


def mission(number):
    return PREFIX + f"quest/u8_4/blood_brothers/mission{number:02}"


def flag(name):
    return PREFIX + "crystalserver/quest/u8_4/blood_brothers/" + name


def state(track, before, after, *, preserve=False):
    value = {"track": track, "minimum": before, "maximum": before, "set": after}
    if preserve:
        value["preserve"] = True
    return value


def build(root, pin):
    sys.path.insert(0, str(root / "tools/content-schema/world-authoring"))
    from world_region_codec import decode_region

    placements = root / "content/world/placements"
    palette = json.loads((placements / "index.json").read_text())["palette"]

    def selector(at, appearance):
        x, y, z = at
        path = placements / f"region-z{z:02}-x{x // 256:03}-y{y // 256:03}.b3"
        raw = path.read_bytes()
        _, _, _, sectors = decode_region(raw)
        tiles = (tile for _, group in sectors for tile in group)
        tile = next(tile for tile in tiles if tile[:2] == (x, y))
        top = [palette[index]["source_item_id"] for index, depth, _ in tile[-1] if depth == 0]
        if top.count(appearance) != 1:
            raise ValueError(f"Blood Brothers placement mismatch {at} {appearance}")
        pos = position(*at)
        witness = f"{path.relative_to(root)}:1:sha256:{hashlib.sha256(raw).hexdigest()}"
        return {"position": pos, "appearance": appearance, "native": {
            "position": pos, "ordinal": top.index(appearance), "appearance": appearance,
        }}, witness

    def row(name, trigger, at, appearance, storage, source, effects):
        target, witness = selector(at, appearance)
        return {
            "key": f"oteryn:quest-callback/blood-brothers-{name}",
            "quest": QUEST, "trigger": trigger, "selector": target,
            "requires_world_admission": True, "storage": storage, "effects": effects,
            "reversible": False, "passages": [], "offerings": [], "return_on_failure": False,
            "sources": [f"crystal:{pin}:{source}", witness],
        }

    def encounter(room_min, room_max, *monsters):
        return {
            "minimum_level": 0, "players": [], "room_min": position(*room_min),
            "room_max": position(*room_max),
            "monsters": [{"position": position(*at), "creature": f"oteryn:creature.{kind}"}
                         for kind, at in monsters],
        }

    def awaken(mission_number, name):
        return [
            state(mission(mission_number), 1, 1, preserve=True),
            # Quest receipt tracks the committed activation independently of Julius's report.
            {"track": flag(name + "_activations"), "minimum": -1, "maximum": 2147483646,
             "set": 1, "increment": True},
        ]

    marziel = row("marziel-blood", "step_in", (32940, 31458, 2), 8695,
                  awaken(9, "marziel"), SOURCE + "movements_marziel_blood.lua:10-44", {
        "encounter_deployment": {
            "kind": "in_place", "sex": "female", "on_clear": {
                "destination": position(32940, 31460, 1),
                "monsters": [
                    {"position": position(32940, 31458, 1), "creature": "oteryn:creature.marziel"},
                    {"position": position(32939, 31458, 1), "creature": "oteryn:creature.vampire"},
                ],
            },
        },
        "target_transform": {
            "position": position(32940, 31457, 2), "from": 8325, "to": 8326, "reset_after_ms": 0,
        },
        "carried_inputs": [{"item": item(2874), "count": 1, "fluid_subtype": 5}],
        "encounter": encounter((32936, 31456, 2), (32944, 31464, 2),
                               ("vampire_bride", (32938, 31458, 2)),
                               ("vampire_bride", (32942, 31458, 2))),
    })
    marziel["sources"].append(
        f"crystal:{pin}:data-global/scripts/creaturescripts/monster/vampire_bride_death.lua:4-49"
    )
    arthei = row("arthei-tear", "use", (32953, 31440, 2), 8325,
                 awaken(10, "arthei"), SOURCE + "actions_ghost_tear.lua:3-41", {
        "transform": 8326,
        "encounter_deployment": {
            "kind": "area", "minimum": position(32949, 31439, 2),
            "maximum": position(32957, 31447, 2), "destination": position(32953, 31444, 1),
        },
        "encounter": encounter((32949, 31439, 1), (32957, 31447, 1),
                               ("arthei", (32953, 31441, 1)),
                               ("vampire", (32952, 31441, 1)),
                               ("vampire", (32954, 31441, 1))),
    })
    arthei["item_on_target"] = {"item": item(8746), "count": 1, "selected_instance": True}
    book = row("castle-book", "use", (32961, 31471, 6), 2435, [
        state(mission(6), 1, 1, preserve=True),
        state(flag("castle_book"), 0, 1),
        state(flag("library_door"), 0, 1),
    ], SOURCE + "actions_castle_book.lua:3-37", {
        "item_reward": {"item": item(28483), "count": 1, "contents": []},
    })
    crystal = row("blood-crystal", "use", (32776, 31105, 10), 2472, [
        state(mission(5), 1, 1, preserve=True),
        state(flag("blood_crystal_claimed"), -1, 1),
    ], SOURCE + "actions_blood_crystal.lua:1-16", {
        "item_reward": {"item": item(8453), "count": 1, "contents": []},
    })
    callbacks = [arthei, book, crystal, marziel]
    boreth = encounter((32936, 31474, 1), (32944, 31482, 1),
                        ("boreth", (32940, 31476, 1)),
                        ("plaguethrower", (32938, 31476, 1)),
                        ("plaguethrower", (32942, 31476, 1)))
    boreth_area = {"kind": "area", "minimum": position(32936, 31474, 2),
                   "maximum": position(32944, 31482, 2), "destination": position(32940, 31478, 1)}
    plants = [flag(f"plant{index}") for index in range(1, 4)]
    for index, plant in enumerate(plants):
        at = (32939 + index, 31476, 2)
        other = [track for track in plants if track != plant]
        # These three guards partition the two other plants without an ambiguous match.
        for name, guards, deploy in [
            ("first", [state(other[0], 0, 0, preserve=True)], False),
            ("second", [state(other[0], 1, 1, preserve=True),
                        state(other[1], 0, 0, preserve=True)], False),
            ("last", [state(track, 1, 0) for track in other], True),
        ]:
            storage = [state(mission(7), 1, 1, preserve=True), state(plant, 0, int(not deploy))]
            storage.extend(guards)
            effects = {"encounter": boreth, "encounter_deployment": boreth_area} if deploy else {}
            if deploy:
                storage.append(awaken(7, "boreth")[1])
                effects["target_transform"] = {
                    "position": position(32940, 31475, 2), "from": 8325, "to": 8326, "reset_after_ms": 0,
                }
            callback = row(
                f"boreth-plant-{index + 1}-{name}", "use", at, 2187, storage,
                "data-global/scripts/quests/others/actions_fire_bug.lua:29-80", effects,
            )
            callback["item_on_target"] = {
                "item": item(5467), "count": 1, "selected_instance": True, "reusable": True,
            }
            callbacks.append(callback)

    lersatio = encounter((32963, 31456, 1), (32972, 31465, 1),
                          ("lersatio", (32967, 31459, 1)),
                          ("vampire", (32966, 31459, 1)),
                          ("vampire", (32968, 31459, 1)))
    # Use a free arrival square adjacent to the boss. Channel requires monster
    # spawns and player landings to own distinct cells before publishing.
    lersatio_area = {"kind": "area", "minimum": position(32963, 31456, 2),
                     "maximum": position(32972, 31465, 2), "destination": position(32967, 31460, 1)}
    for index, at in enumerate([(32965, 31457, 2), (32966, 31456, 2), (32968, 31456, 2)]):
        for count in (0, 1):
            storage = [state(mission(8), 1, 1, preserve=True), state(flag("mirror_counter"), count, 1 - count)]
            effects = {"transform": 8721}
            if count == 0:
                effects["reset_after_ms"] = 30_000
            else:
                storage.append(awaken(8, "lersatio")[1])
                effects.update(encounter=lersatio, encounter_deployment=lersatio_area)
            callbacks.append(row(
                f"lersatio-mirror-{index + 1}-{count}", "use", at, 8667, storage,
                SOURCE + "actions_lersatio_mirrors.lua:12-80", effects,
            ))
    return sorted(callbacks, key=lambda callback: callback["key"])


REPORT_TOPICS = {6: 28, 7: 30, 8: 31, 9: 32, 10: 33}


def report_offers():
    for number, topic in REPORT_TOPICS.items():
        yield {
            "npc": "oteryn:npc.julius", "keywords": ["mission"], "topic": 0,
            "next_topic": topic,
            "storage": [state(mission(number), 1, 1, preserve=True)],
            "reply": ["Do you have the proof I asked you to bring?"],
        }

    for keyword, topic, next_topic, reply in [
        ("kala", 0, 1, "How do you know my name?"),
        ("diary", 1, 2, "Have you read the diary?"),
        ("yes", 2, 3, "Tell me what became of Arthei."),
        ("vampire", 3, 4, "Can we still help him?"),
        ("free soul", 4, 5, "You will have to awaken him first."),
    ]:
        yield {
            "npc": "oteryn:npc.a_fading_memory", "keywords": [keyword],
            "topic": topic, "next_topic": next_topic, "reply": [reply],
            "storage": [state(mission(10), 1, 1, preserve=True)],
        }


def reports(pin):
    source = f"crystal:{pin}:data-global/npc/julius.lua"
    for number, given, unlock, lines in [
        (6, 28483, "boreth_door", "430-443"),
        (7, 8717, "lersatio_door", "450-463"),
        (8, 8718, "arthei_marziel_door", "467-480"),
        (9, 8719, "arthei_door", "484-496"),
        (10, 8720, None, "500-510"),
    ]:
        storage = [state(mission(number), 1, 2)]
        if unlock is not None:
            storage.extend([state(mission(number + 1), 0, 1), state(flag(unlock), 0, 1)])
        if number == 6:
            storage.append(state(flag("castle_book"), 1, 1, preserve=True))
        yield {
            "key": f"oteryn:quest-reward/questpc7-blood-brothers-report-{number}",
            "quest": QUEST, "npc": "oteryn:npc.julius", "keywords": ["yes"],
            "topic": REPORT_TOPICS[number], "next_topic": 0,
            "take": [{"item": item(given), "count": 1}],
            "give": {"item": item(9041), "count": 1, "contents": []} if number == 10 else None,
            "outfit": None, "achievement": None, "completes": number == 10,
            "reply": ["You have completed my investigation. Please accept this crest."]
            if number == 10 else ["Thank you for bringing that to me."],
            "storage": storage, "sources": [f"{source}:{lines}"],
        }



def ashes(pin):
    for number, creature, dust in [
        (7, "boreth", 8717), (8, "lersatio", 8718), (9, "marziel", 8719), (10, "arthei", 8720),
    ]:
        yield {
            "key": f"oteryn:quest-reward/questpc7-blood-brothers-ashes-{creature}",
            "quest": QUEST, "npc": "oteryn:npc.julius", "keywords": ["ashes"],
            "topic": 0, "next_topic": 0,
            "storage": [state(mission(number), 1, 1, preserve=True),
                        state(flag(creature + "_ashes"), -1, 1)],
            "carried_item": item(5942), "creature_target": f"oteryn:creature.{creature}",
            "corpse_target": {"appearance": 8109, "maximum_age_ms": 60000},
            "take": [], "present": [{"item": item(5942), "count": 1}],
            "give": {"item": item(dust), "count": 1, "contents": []},
            "outfit": None, "achievement": None, "reply": ["You collect the ashes."],
            "sources": [f"crystal:{pin}:data-global/scripts/actions/tools/skinning.lua:180-225"],
        }



def supplies(pin):
    yield {
        "key": "oteryn:quest-reward/questpc7-blood-brothers-charge-crystal",
        "quest": QUEST, "npc": "oteryn:npc.a_wandering_soul", "keywords": ["blood crystal"],
        "topic": 0, "next_topic": 0,
        "storage": [{"track": mission(5), "minimum": 2, "maximum": 4, "set": 2, "preserve": True}],
        # Every blood crystal, also one bought from Black Bert, can be charged again.
        "repeatable": True,
        "take": [{"item": item(8453), "count": 1}],
        "give": {"item": item(8225), "count": 1, "contents": []},
        # A Wandering Soul charges this crystal for one day (Fandom, mission 5).
        "mint_decay": {"duration_millis": 86_400_000, "target": item(8453)},
        "outfit": None, "achievement": None, "reply": ["The crystal absorbs a trace of my grief."],
        "sources": [
            f"crystal:{pin}:data-global/npc/a_wandering_soul.lua:83-95",
            "https://tibia.fandom.com/wiki/Blood_Crystal_(Charged)",
        ],
    }
    yield {
        "key": "oteryn:quest-reward/questpc7-blood-brothers-ghost-tear",
        "quest": QUEST, "npc": "oteryn:npc.a_fading_memory", "keywords": ["awaken"],
        "topic": 5, "next_topic": 0,
        "storage": [state(mission(10), 1, 1, preserve=True)],
        "state_ops": [{
            "track": flag("kala_cooldown"),
            "from": {"kind": "elapsed_at_least", "seconds": 20 * 60 * 60},
            "effect": {"kind": "set_now"},
        }],
        "per_occurrence_mint": True,
        "take": [], "give": {"item": item(8746), "count": 1, "contents": []},
        "outfit": None, "achievement": None,
        "reply": ["Take this tear with you when you awaken him."],
        "sources": [f"crystal:{pin}:data-global/npc/a_fading_memory.lua:57-69",
                    f"crystal:{pin}:data-global/npc/a_fading_memory.lua:108-118"],
    }



def tracks(pin):
    yield {
        "key": flag("kala_cooldown"), "quest": QUEST,
        "initial": 0, "min": 0, "max": 9223372036854775807, "writable": True,
        "sources": [f"crystal:{pin}:data-global/npc/a_fading_memory.lua:57-69"],
    }
