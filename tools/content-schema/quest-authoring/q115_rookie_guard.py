"""Author the playable Rookie Guard route from the Crystal callbacks and map."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.the_rookie_guard_quest"
TRACK = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/"
PIN = "201189f871d23597b82caf88fd611454a2ddefb8"
SCRIPTS = {
    2: "defence", 3: "rational_request", 4: "home_brewed", 5: "web_terror",
    6: "run_like_wolf", 7: "attack", 9: "rock_troll", 10: "tomb_raiding",
    11: "sweet_poison", 12: "into_fortress",
}


def source(path):
    return f"crystal:{PIN}:data-global/{path}"


def item(identity, count=1):
    return {"item": f"oteryn:item.tibia.i{identity}", "count": count}


def reward(identity, count=1, contents=(), additional=()):
    return {**item(identity, count), "contents": [item(i) for i in contents],
            "additional": [item(i) for i in additional]}


def state(name, before, after=None, *, maximum=None, **options):
    if isinstance(name, int):
        name = f"mission{name:02}"
    return {"track": TRACK + name, "minimum": before,
            "maximum": before if maximum is None else maximum,
            "set": before if after is None else after,
            **({"preserve": True} if after is None else {}), **options}


def pos(cell):
    x, y, floor = cell
    return {"x": x, "y": y, "floor": -floor}


def world(mission, name, cell, appearance, storage, *, trigger="use", text=None, **options):
    script = ("scripts/quests/the_rookie_guard/missions.lua" if mission == 8 else
              f"scripts/quests/the_rookie_guard/mission{mission:02}_{SCRIPTS[mission]}.lua")
    return {"key": f"oteryn:quest-callback/rookie-{name}", "quest": QUEST,
            "trigger": trigger, "selector": {"position": pos(cell), "appearance": appearance,
                                             "unique": None, "action": None},
            "requires_world_admission": True, "lever": None, "reversible": False,
            "passages": [], "teleport": None, "storage": storage, "offerings": [],
            "return_on_failure": False, "failure_message": None, "success_message": text,
            "sources": [source(script), source("startup/tables/item.lua"),
                        source("startup/tables/tile.lua")], **options}


def tool(identity, *, reusable=False, replacement=None, target_replacement=None, target_remove=False):
    return {"item": item(identity)["item"], "count": 1, "reusable": reusable,
            "selected_instance": True, "replacement": item(replacement)["item"] if replacement else None,
            "target_replacement": target_replacement, "target_remove": target_remove}


def npc(name, keyword, storage, text, *, speaker="vascalir", give=None, take=(), **options):
    if name in {"defence", "rats", "rats-done", "herbs", "herbs-delivered", "potions", "ring",
                "home-brewed", "spider", "spider-done", "wolf", "library-search", "library-done",
                "library-lost", "bank", "trolls", "trolls-done", "tomb", "tomb-report", "wasp-poison",
                "wasp-reward", "fortress-start"}:
        options["sources"] = [source(f"npc/{speaker}.lua"),
                              "https://tibia.fandom.com/wiki/The_Rookie_Guard_Quest/Spoiler#Transcripts"]
    return {"key": f"oteryn:quest-reward/rookie-{name}", "quest": QUEST,
            "npc": f"oteryn:npc.{speaker}", "topic": 0, "next_topic": 0,
            "keywords": [keyword], "storage": storage, "reply": [text],
            "give": give, "take": [item(i) for i in take], "outfit": None, "achievement": None,
            "sources": [source(f"npc/{speaker}.lua")], **options}


def early_world():
    rows = []
    for index, cell in enumerate([(32080, 32183, 8), (32080, 32184, 8), (32081, 32184, 8)], 1):
        row = world(2, f"stone-pile-{index}", cell, 12725,
                    [state(2, 1, 2, maximum=3, at_least=True)],
                    state_ops=[{
                        "track": TRACK+"stone_pile_timer",
                        "from": {"kind": "elapsed_at_least", "seconds": 120},
                        "effect": {"kind": "set_now"},
                    }],
                    effects={"item_reward": reward(12724), "item_reward_per_use": True},
                    text="Take this stone to an unloaded catapult.")
        row["selector"]["native"] = {"position": pos(cell), "ordinal": 1, "appearance": 12725}
        rows.append(row)
    for index, (cell, appearance) in enumerate([
        ((32098, 32176, 5), 5597), ((32105, 32189, 5), 5609),
        ((32105, 32194, 5), 5609), ((32109, 32200, 5), 5597),
    ], 1):
        rows.append(world(2, f"catapult-{index}", cell, appearance,
                          [state(2, 2, 4, maximum=3, add=1), state(f"q115/catapult-{index}", 0, 1)],
                          track_initials={TRACK+f"q115/catapult-{index}": 0},
                          activation={"track": TRACK+"mission02", "minimum": 2, "maximum": 3},
                          item_on_target=tool(12724), text="You loaded this catapult.", experience=5))
    rows.extend([
        world(5, "grease", (32011, 32091, 11), 12727, [state(5, 1, 2)],
              text="Rub the grease on before entering the spider chamber."),
        world(5, "web", (32011, 32076, 12), 183, [state(5, 2, 3)],
              text="You collected a web sample. Return to Vascalir."),
        world(6, "skinning-knife", (32135, 32133, 8), 111, [state(6, 2, 3)],
              effects={"item_reward": reward(12672)}, text="You found a skinning knife."),
        world(6, "wolf-hide", (32109, 32132, 11), 12739, [state(6, 3, 4)],
              item_on_target=tool(12672, replacement=12740), text="Take the hide to the den exit.",
              experience=50),
        world(6, "den-exit", (32147, 32125, 11), None, [state(6, 4, 6)], trigger="step_in",
              text="Take the recovered hide to Tom."),
        world(7, "library", (32083, 32141, 10), 4073,
              [state(7, 1), state("library_chest", 0, 1)],
              effects={"item_reward": reward(12675)}, text="You recovered the library book."),
        world(9, "tunnel", (32059, 32135, 10), None, [state(9, 1, 2)], trigger="step_in",
              effects={"magic": {"position": pos((32059, 32132, 10)), "effect": 56}},
              text="You've reached the newly dug troll tunnel. Take what you find in this chest and use it to bring down all support beams!"),
        world(9, "pick", (32059, 32132, 10), 12764,
              [state(9, 2, maximum=7), state("q115/tunnel-pick", 0, 1)],
              track_initials={TRACK+"q115/tunnel-pick": 0}, effects={"item_reward": reward(3456)}),
        world(9, "tunnel-exit", (32059, 32136, 9), None, [state(9, 7, 8)], trigger="step_in",
              text="You hear a crumbling below you. The tunnel collapsed. Vascalir will be pleased to hear about that."),
        world(10, "sarcophagus", (32145, 32204, 10), 1992,
              [state(10, 1), state("sarcophagus", 0, 1)],
              effects={"item_reward": reward(12674)}, text="You found the bone."),
        world(11, "wasp-tower", (32000, 32142, 7), None, [state(11, 1, 2)], trigger="step_in",
              text="You've found the wasp tower. Kill a wasp and use the flask you got from Vascalir on its corpse to retrieve some of its poison."),
    ])
    for index, cell in enumerate([(32067, 32143, 10), (32060, 32140, 10), (32065, 32134, 10),
                                  (32070, 32132, 10), (32076, 32129, 10)], 1):
        track = f"q115/pillar-{index}"
        rows.append(world(9, f"pillar-{index}", cell, 1600,
                          [state(9, 2, 7, maximum=6, add=1), state(track, 0, 1)],
                          track_initials={TRACK+track: 0},
                          activation={"track": TRACK+"mission09", "minimum": 2, "maximum": 6},
                          item_on_target=tool(3456, reusable=True)))
    return rows


def fortress():
    def use(name, cell, appearance, storage, **options):
        return world(12, name, cell, appearance, storage, **options)

    def step(name, cell, storage, *, destination=None, appearance=None, **options):
        return world(12, name, cell, appearance, storage, trigger="step_in",
                     teleport=pos(destination) if destination else None, **options)

    entry = (31948, 32174, 10)
    retreat = (31954, 32174, 10)
    rows = [
        use("academy-supplies", (32109, 32187, 8), 4073,
            [state(12, 1, 2)], effects={"item_reward": reward(2853, contents=(12788, 12789, 12784, 12674))},
            text="Take these supplies to the fortress."),
        use("knock-out-guard", (31968, 32152, 7), 12790, [state(12, 2, 3, maximum=3, at_least=True)],
            item_on_target=tool(12789, reusable=True),
            effects={"transform": 12791, "reset_after_ms": 60000},
            text="Use the unconscious guard to disguise yourself."),
        use("orc-disguise", (31968, 32152, 7), 12791, [state(12, 3, 4)],
            disguise={"track": TRACK+"mission12", "minimum": 4, "maximum": 6,
                      "creature": "oteryn:creature.orc"},
            text="Your disguise should get you through the entrance."),
        step("fortress-gate", (31986, 32158, 7), [state(12, 4, 5)],
             destination=(31985, 32158, 7), failure_message="This guard will definitely not let you pass. Sneak around the fortress to find a way to disguise yourself.",
             text="You sneaked into the orc fortress. Careful now, don't go outside again.", return_on_failure=True),
        step("fortress-gate-south", (31986, 32159, 7), [state(12, 4, 5)],
             destination=(31985, 32159, 7), failure_message="This guard will definitely not let you pass. Sneak around the fortress to find a way to disguise yourself.",
             text="You sneaked into the orc fortress. Careful now, don't go outside again.", return_on_failure=True),
        use("distract-guard", (31977, 32150, 7), 12792, [state(12, 5, 6)],
            item_on_target=tool(12674, target_remove=True), effects={"reset_after_ms": 120000},
            text="The guard is distracted. Descend into the kitchen.", experience=50),
        step("fortress-interior", (31977, 32149, 8), [state(12, 6, 7)],
             text="You've managed to reach the interior of the orc fortress. Be prepared for a fight - and look for the soup cauldron."),
        use("poison-soup", (31987, 32154, 8), 2008, [state(12, 7, 8)],
            item_on_target=tool(12784), text="The soup is poisoned. Find the entrance to the lair.",
            experience=50),
        step("lair", (31977, 32166, 9), [state(12, 9, 10, maximum=10, at_least=True)],
             destination=(31980, 32173, 10), appearance=1959,
             effects={"teleport_effect": 11, "clear_area": {
                 "minimum": pos((31975, 32164, 9)), "maximum": pos((31979, 32168, 9)),
                 "creatures": ["oteryn:creature.furious_orc_berserker"],
             }}, return_on_failure=True, failure_message="Lure the berserker away from the lair entrance."),
        step("fortress-admission", entry, [state(12, 11, 12, maximum=12, at_least=True)],
             appearance=1959, return_on_failure=True, text="Defeat Kraknaknork within five minutes.",
             effects={
                 "encounter": {
                     "busy": "A player is already inside the boss room.",
                     "minimum_level": 1, "players": [{"from": pos(entry), "to": pos((31944, 32174, 10))}],
                     "monsters": [{"position": pos((31930, 32170, 10)),
                                   "creature": "oteryn:creature.kraknaknork"}],
                     "room_min": pos((31929, 32165, 10)), "room_max": pos((31945, 32175, 10)),
                 },
                 "encounter_recovery": {"timeout_ms": 300000, "return_to": pos((31980, 32173, 10))},
             }),
        step("retreat", (31945, 32174, 10), [state(12, 12, 12)], destination=retreat,
             appearance=1959, effects={"teleport_effect": 11}, text="You retreated from the fight."),
        step("treasure-entry", (31929, 32171, 10), [state(12, 12, 13)],
             destination=(31932, 32171, 11), appearance=1959, return_on_failure=True,
             effects={"encounter_victory": "oteryn:quest-callback/rookie-fortress-admission",
                      "teleport_effect": 11}),
        step("treasure-exit", (31932, 32167, 11), [state(12, 13, 14)],
             destination=(32016, 32150, 7), appearance=1959,
             effects={"teleport_effect": 11}, text="Report your victory to Vascalir."),
    ]
    switches = [
        ((31975, 32170, 10), (31974, 32174, 10)),
        ((31961, 32168, 10), (31962, 32174, 10)),
        ((31957, 32190, 10), (31960, 32184, 10)),
        ((31968, 32179, 10), (31953, 32187, 10)),
        ((31949, 32187, 10), (31972, 32183, 10)),
        ((31976, 32180, 10), (31952, 32174, 10)),
    ]
    for index, (lever, barrier) in enumerate(switches, 1):
        storage = [state(12, 10, 11, maximum=12, at_least=True)] if index == 6 else [state(12, 10, 10, maximum=12, at_least=True)]
        rows.append(use(f"barrier-lever-{index}", lever, 9110, storage,
                        passages=[{"position": pos(barrier), "appearance": 12796, "replacement": None}],
                        effects={"passages_reset_after_ms": 60000},
                        text="The corresponding barrier is down for one minute."))
    # Crystal mission12_into_fortress.lua:386-430. Only the live barrier
    # answers the step. The lever hides its placement for the open minute.
    destinations = [(31977, 32174), (31964, 32174), (31958, 32184),
                    (31955, 32187), (31970, 32183), (31954, 32174)]
    for index, ((_, barrier), destination) in enumerate(zip(switches, destinations, strict=True), 1):
        rows.append(step(f"barrier-return-{index}", barrier,
                         [state(12, 10, 10, maximum=12, read_only=True)],
                         appearance=12796, requires_world_admission=False, destination=(*destination, 10), return_on_failure=True,
                         effects={"teleport_effect": 48, "teleport_departure_effect": True},
                         text=("Kraknaknork maintains strong energy barriers. There is only one way to disable them."
                               if index == 1 else None)))
    for name, cell, appearance, identity, count, stage in [
        ("ruby", (31930, 32169, 11), 4073, 3030, 1, 13),
        ("platinum", (31935, 32169, 11), 4073, 3035, 2, 13),
        ("eggs", (31991, 32157, 8), 4077, 3606, 30, 7),
        ("trunk", (31975, 32170, 8), 12763, 7876, 2, 7),
        ("lair-chest", (31978, 32184, 10), 4077, 7876, 1, 10),
    ]:
        track = f"q115/{name}"
        rows.append(use(name, cell, appearance, [state(12, stage, maximum=13), state(track, 0, 1)],
                        track_initials={TRACK+track: 0}, effects={"item_reward": reward(identity, count)}))
    # The remaining reward containers of Crystal's chest table.
    for mission, name, cell, appearance, identity, count, first, last in [
        (6, "den-chest", (32126, 32137, 9), 2472, 7876, 1, 1, 7),
        (9, "leather-legs", (32058, 32132, 10), 12764, 3559, 1, 2, 10),
        (10, "crypt-box", (32144, 32177, 10), 2469, 3725, 5, 1, 3),
        (10, "crypt-coffin", (32153, 32184, 10), 2476, 7876, 1, 1, 3),
    ]:
        track = f"q115/{name}"
        rows.append(world(mission, name, cell, appearance,
                          [state(mission, first, maximum=last), state(track, 0, 1)],
                          track_initials={TRACK+track: 0}, effects={"item_reward": reward(identity, count)}))
    return rows


# Crystal startup/tables/tile.lua, keyed by the guide action in each mission.
GUIDE_TILES = {
    50312: [(32087, 32181, 7), (32088, 32181, 7), (32089, 32181, 7), (32090, 32181, 7), (32091, 32181, 7),
            (32092, 32181, 7), (32093, 32181, 7), (32094, 32181, 7)],
    50313: [(32081, 32190, 7), (32082, 32190, 7), (32083, 32190, 7), (32084, 32189, 7)],
    50314: [(32095, 32182, 7), (32095, 32183, 7), (32095, 32184, 7), (32095, 32185, 7)],
    50315: [(32096, 32194, 7), (32097, 32194, 7), (32098, 32194, 7)],
    50316: [(32101, 32204, 7), (32101, 32205, 7), (32101, 32206, 7)],
    50317: [(32089, 32197, 7), (32090, 32197, 7), (32091, 32197, 7), (32092, 32197, 7), (32093, 32197, 7)],
    50318: [(32086, 32189, 7), (32086, 32190, 7), (32086, 32191, 7), (32086, 32192, 7), (32086, 32193, 7),
            (32086, 32194, 7), (32086, 32195, 7)],
    50319: [(32091, 32169, 7)],
    50320: [(32084, 32161, 7), (32085, 32161, 7), (32086, 32161, 7), (32087, 32161, 7)],
    50321: [(32097, 32161, 7), (32098, 32161, 7), (32099, 32161, 7), (32100, 32161, 7), (32105, 32161, 7),
            (32106, 32161, 7), (32107, 32161, 7), (32109, 32161, 7), (32110, 32161, 7), (32111, 32161, 7),
            (32112, 32161, 7), (32113, 32161, 7), (32114, 32161, 7), (32115, 32161, 7), (32116, 32161, 7),
            (32117, 32161, 7), (32120, 32161, 7), (32122, 32161, 7), (32124, 32161, 7), (32125, 32161, 7)],
    50322: [(32104, 32181, 7), (32105, 32181, 7), (32106, 32181, 7), (32107, 32181, 7), (32108, 32181, 7),
            (32109, 32181, 7), (32110, 32181, 7), (32111, 32181, 7), (32112, 32181, 7), (32113, 32181, 7),
            (32114, 32181, 7), (32115, 32181, 7), (32116, 32181, 7), (32117, 32181, 7), (32118, 32181, 7),
            (32119, 32181, 7), (32120, 32181, 7), (32121, 32181, 7), (32122, 32181, 7), (32123, 32181, 7),
            (32125, 32181, 7), (32126, 32181, 7), (32129, 32181, 7), (32130, 32181, 7), (32131, 32181, 7),
            (32132, 32181, 7), (32134, 32181, 7), (32135, 32181, 7), (32136, 32181, 7), (32137, 32181, 7)],
    50323: [(32096, 32162, 7), (32096, 32163, 7), (32096, 32164, 7), (32096, 32165, 7), (32096, 32166, 7),
            (32096, 32167, 7), (32096, 32168, 7), (32096, 32169, 7), (32096, 32170, 7), (32096, 32171, 7),
            (32096, 32172, 7), (32096, 32173, 7), (32096, 32174, 7)],
    50324: [(32090, 32143, 7), (32091, 32143, 7), (32092, 32143, 7), (32093, 32143, 7), (32094, 32143, 7),
            (32095, 32143, 7), (32096, 32143, 7), (32096, 32144, 7), (32096, 32145, 7)],
    50325: [(32070, 32147, 6), (32070, 32148, 6)],
    50326: [(32066, 32136, 7), (32067, 32136, 7), (32068, 32136, 7), (32066, 32137, 7), (32068, 32137, 7)],
    50327: [(32052, 32110, 7), (32053, 32110, 7), (32054, 32110, 7), (32056, 32110, 7), (32057, 32110, 7),
            (32058, 32110, 7), (32059, 32110, 7), (32061, 32110, 7), (32062, 32110, 7), (32063, 32110, 7),
            (32064, 32110, 7), (32065, 32110, 7), (32066, 32110, 7), (32067, 32110, 7), (32068, 32110, 7),
            (32069, 32110, 7)],
    50328: [(32001, 32108, 11), (32002, 32108, 11), (32003, 32108, 11)],
    50329: [(32107, 32167, 7), (32107, 32168, 7), (32107, 32169, 7), (32107, 32170, 7)],
    50330: [(32105, 32149, 7), (32106, 32149, 7), (32107, 32149, 7), (32108, 32149, 7), (32109, 32149, 7),
            (32110, 32149, 7), (32111, 32149, 7), (32112, 32149, 7), (32113, 32149, 7), (32114, 32149, 7),
            (32115, 32149, 7), (32116, 32149, 7), (32117, 32149, 7), (32118, 32149, 7), (32119, 32149, 7)],
    50331: [(32120, 32133, 7), (32120, 32134, 7), (32120, 32135, 7), (32120, 32136, 7), (32120, 32137, 7),
            (32120, 32138, 7), (32120, 32139, 7), (32120, 32140, 7), (32120, 32141, 7), (32120, 32142, 7),
            (32120, 32143, 7), (32120, 32144, 7), (32120, 32145, 7), (32120, 32146, 7), (32120, 32147, 7)],
    50332: [(32134, 32136, 7), (32136, 32136, 7), (32138, 32136, 7), (32139, 32136, 7), (32140, 32136, 7),
            (32141, 32136, 7), (32142, 32136, 7), (32143, 32136, 7), (32144, 32136, 7)],
    50333: [(32133, 32136, 8), (32134, 32136, 8), (32135, 32136, 8), (32133, 32137, 8), (32135, 32137, 8),
            (32133, 32138, 8), (32134, 32138, 8), (32135, 32138, 8)],
    50335: [(32096, 32200, 7), (32097, 32200, 7), (32098, 32200, 7)],
    50336: [(32096, 32191, 8)],
    50337: [(32089, 32157, 9), (32090, 32157, 9), (32091, 32157, 9)],
    50338: [(32089, 32154, 10)],
    50340: [(32085, 32145, 10), (32090, 32145, 10), (32091, 32145, 10)],
    50341: [(32083, 32143, 10)],
    50342: [(32088, 32147, 6)],
    50343: [(32094, 32140, 7), (32095, 32140, 7), (32096, 32140, 7), (32097, 32140, 7), (32098, 32140, 7),
            (32099, 32140, 7)],
    50346: [(32128, 32174, 7), (32128, 32176, 7), (32128, 32177, 7), (32128, 32178, 7), (32128, 32179, 7),
            (32128, 32180, 7), (32128, 32181, 7), (32128, 32184, 7), (32128, 32185, 7), (32128, 32186, 7),
            (32128, 32187, 7), (32128, 32188, 7), (32128, 32189, 7), (32128, 32191, 7), (32128, 32193, 7),
            (32128, 32194, 7), (32128, 32196, 7), (32128, 32197, 7), (32128, 32198, 7), (32129, 32198, 7)],
    50347: [(32129, 32201, 7), (32129, 32202, 7), (32131, 32204, 7), (32132, 32204, 7)],
    50348: [(32146, 32187, 9), (32147, 32187, 9)],
    50349: [(32140, 32202, 10), (32140, 32203, 10)],
    50350: [(32091, 32147, 7), (32092, 32147, 7), (32093, 32147, 7), (32094, 32147, 7)],
    50351: [(32065, 32156, 7)],
    50352: [(32002, 32152, 7), (32003, 32152, 7), (32004, 32152, 7), (32005, 32152, 7)],
    50353: [(31999, 32142, 7), (32000, 32142, 7)],
    50354: [(32108, 32190, 8), (32109, 32190, 8), (32110, 32190, 8)],
    50355: [(31968, 32148, 7), (31969, 32148, 7)],
    50357: [(31976, 32151, 7), (31978, 32151, 7), (31976, 32152, 7), (31978, 32152, 7), (31972, 32152, 7),
            (31973, 32152, 7), (31974, 32152, 7), (31975, 32152, 7), (31979, 32152, 7), (31980, 32152, 7),
            (31981, 32152, 7), (31982, 32152, 7)],
    50358: [(31977, 32151, 7), (31977, 32152, 7)],
    50360: [(31981, 32157, 8), (31981, 32158, 8), (31981, 32159, 8), (31981, 32160, 8), (31982, 32160, 8),
            (31983, 32160, 8), (31984, 32160, 8), (31985, 32160, 8), (31986, 32160, 8), (31987, 32160, 8),
            (31988, 32160, 8)],
    50361: [(31978, 32173, 8), (31979, 32173, 8)],
    50362: [(31978, 32178, 8), (31979, 32178, 8)],
    50363: [(31951, 32173, 10), (31951, 32174, 10)],
}


# Action, mission, inclusive stage range, optional arrow and message. The
# academy supplies callback already moves mission 12 to stage 2 on opening.
GUIDES = [
    (50312, 2, 1, 4, None,
     "This road is the main access of the village. You might want to finish your business here first."),
    (50312, 3, 1, 1, None,
     "This road is the main access of the village. You might want to finish your business here first."),
    (50313, 2, 1, 1, (32082, 32189, 7),
     "This is the house Vascalir mentioned. You should find a stone pile in the cellar. Use it to get a stone!"),
    (50314, 2, 2, 3, (32097, 32184, 7),
     "This is Norma's bar. If you go to the roof, you should find one of the catapults that need to be filled with stones."),
    (50315, 2, 2, 3, (32098, 32190, 7),
     "These stairs lead up to the roof of the academy. Up there you should find TWO of the catapults."),
    (50316, 2, 2, 3, (32104, 32205, 7),
     "This is Obi's shop. Up on his roof you should find one of the catapults Vascalir mentioned."),
    (50317, 4, 1, 1, (32090, 32201, 7),
     "This is not the way to Lily. Follow the road leading to the south-west to find her shop."),
    (50318, 4, 2, 2, (32090, 32190, 7),
     "This is not the way to Hyacinth. Follow the path to the north exit of the village."),
    (50319, 4, 2, 2, (32096, 32169, 7),
     "Follow the path to the east to find Hyacinth's little house."),
    (50319, 6, 2, 2, (32094, 32169, 7),
     "Follow the path east, and when it splits, head north-east to find the wolf forest."),
    (50319, 9, 1, 1, (32091, 32166, 7),
     "Follow the path to the north past the hill to reach the troll caves."),
    (50319, 10, 1, 1, (32095, 32169, 7),
     "Follow the way to the east and go south to reach the graveyard."),
    (50319, 11, 1, 1, (32090, 32165, 7),
     "To reach the wasps' nests follow the path to the north and cross the bridge to the west as if you wanted to reach the spiders."),
    (50319, 12, 2, 2, (32091, 32166, 7),
     "Follow the path to the north, cross the bridge to the south and walk west to reach the orc fortress."),
    (50320, 4, 2, 2, (32092, 32164, 7),
     "This is not the way to Hyacinth. Follow the path to the east to find Hyacinth's little house."),
    (50321, 4, 2, 2, None,
     "This is not the way to Hyacinth. Stay on the path a little more to the south to find Hyacinth's little house."),
    (50321, 10, 1, 1, None,
     "This is not the way to the crypt. Go south to reach the graveyard."),
    (50322, 4, 2, 2, None,
     "This is not the way to Hyacinth. Stay on the path a little more to the north to find Hyacinth's little house."),
    (50323, 5, 1, 1, None,
     "This is not the way to the tarantula's lair. Head northwest and go up the little ramp."),
    (50323, 9, 1, 1, (32091, 32166, 7),
     "This is not the way to the troll caves. Follow the path to the north past the hill to reach them."),
    (50324, 5, 1, 1, (32090, 32147, 7),
     "This is not the way to the tarantula's lair. Head up the little ramp to the southwest."),
    (50325, 5, 1, 1, (32069, 32145, 6),
     "Walk to the north and down the stairs to reach the tarantula's lair."),
    (50325, 11, 1, 1, (32068, 32149, 6),
     "Take the southern stairs down the bridge to go to the wasps' lair."),
    (50326, 5, 1, 1, (32067, 32132, 7),
     "Follow the small path to the north to reach the spider lair."),
    (50327, 5, 1, 1, (32051, 32110, 7),
     "Walk to the west from here to reach the hole leading to the tarantula lair."),
    (50328, 5, 1, 2, (32003, 32109, 11),
     "Remember that you have to aquire a web sample for Vascalir. You should not leave this cave without it."),
    (50329, 6, 2, 2, (32109, 32166, 7),
     "Follow the north-eastern path into the forest. Beware of wolves!"),
    (50330, 6, 2, 2, None,
     "This is not the way into the wolf forest. Stay on the southern path leading to the north-east!"),
    (50331, 6, 2, 2, None,
     "This is not the way into the wolf forest. Stay on the southern path leading to the north-east!"),
    (50332, 6, 2, 2, (32138, 32132, 7),
     "This hole leads into the wolves' den. Only enter if you have full health and food - this might be dangerous."),
    (50333, 6, 3, 3, None,
     "It seems plans changed. It's up to you now to find a dead war wolf and use the skinning knife on it to get some leather."),
    (50335, 7, 1, 1, (32097, 32197, 7),
     "The library vault is below the academy. Go north and head down several stairs until you find a quest door."),
    (50335, 8, 1, 1, (32097, 32197, 7),
     "The bank is below the academy. Go north and head down the stairs and to the right."),
    (50335, 12, 1, 1, (32097, 32197, 7),
     "You don't have the bag with the items yet. Open the door in the basement of the academy to the left of Paulie to get them!"),
    (50336, 7, 1, 1, (32095, 32188, 8),
     "Head through the northern door and follow the hallways to find the library vault."),
    (50336, 8, 1, 1, (32100, 32191, 8),
     "Go to the right to find the bank and talk to Paulie."),
    (50337, 7, 1, 1, (32089, 32154, 9),
     "Go down the stairs to reach the vault. It smells like fire down there. Make sure you are healthy!"),
    (50338, 7, 1, 1, None,
     "The vault is on fire! There is almost no air in here. You don't have much time to find the book. Hurry!"),
    (50340, 7, 1, 1, (32083, 32141, 10),
     "This must be the chest with the book - but it's covered in flames!"),
    (50341, 7, 1, 1, (32082, 32143, 10),
     "Right-click on the grey rune on the table and then left-click on the fire! You can't take the rune, but it works."),
    (50342, 9, 1, 1, (32089, 32147, 6),
     "This is not the way to the troll caves. Go back down the stairs and walk north to find them."),
    (50343, 9, 1, 1, (32094, 32137, 7),
     "This is not the way to the troll caves. Go back down the stairs and walk north to find them."),
    (50346, 10, 1, 1, (32124, 32177, 7),
     "This is not the way to the crypt. Go south-west to reach the graveyard."),
    (50347, 10, 1, 1, (32131, 32201, 7),
     "This is the crypt Vascalir was talking about. Explore it and search the coffins - one of them must hold a nice fleshy bone."),
    (50348, 10, 1, 1, (32147, 32185, 9),
     "This door seems to lead deeper into the crypt. Go downstairs and look for a special coffin. Beware of the walking dead!"),
    (50349, 10, 1, 1, (32145, 32204, 10),
     "This sarcophagus seems special. Sarcophagi are said to conserve meat longer than normal coffins - maybe you get lucky."),
    (50349, 10, 1, 1, (32136, 32202, 10),
     "Now that you have a fleshy bone, it's time to find out what Vascalir wanted with it.", 1),
    (50350, 11, 1, 1, (32090, 32147, 7),
     "Cross the bridge to the west and go south to reach the wasps' nest."),
    (50351, 11, 1, 1, (32063, 32159, 7),
     "Follow the path to the west to find the wasps' lair."),
    (50351, 12, 2, 2, (32063, 32159, 7),
     "Follow the path to the west to reach the orc fortress."),
    (50352, 11, 1, 1, (32003, 32148, 7),
     "This is not the way to the wasps' lair. Choose the northern path to reach it."),
    (50352, 12, 2, 2, None,
     "You're entering orcland."),
    (50353, 11, 1, 1, None,
     "You've found the wasp tower. Kill a wasp and use the flask you got from Vascalir on its corpse to retrieve some of its poison."),
    (50354, 12, 1, 1, (32109, 32187, 8),
     "This chest should contain everything you need to infiltrate the fortress."),
    (50354, 12, 2, 2, None,
     "Those items should be what you need to infiltrate the fortress. Go back near the wasps' nest and walk south from there."),
    (50355, 12, 2, 2, None,
     "This orc has turned his back to you and is obviously taking a break. Use the rolling pin on him to knock him out!"),
    (50357, 12, 5, 5, None,
     "You cannot hope to sneak past this guard. Maybe some distraction would help? You could try using the fleshy bone on him..."),
    (50358, 12, 5, 14, None,
     "You cannot hope to sneak past this guard. Maybe some distraction would help? You could try using the fleshy bone on him..."),
    (50360, 12, 7, 7, None,
     "You're apperently in the kitchen. If you find a big cauldron, use the flask of wasp poison on it."),
    (50361, 12, 7, 7, None,
     "You haven't used the poison on Kraknaknork's soup yet. Don't try to fight him before that - or he will definitely kill you."),
    (50362, 12, 8, 8, None,
     "Got your tarantula trap ready? You might need to use it soon..."),
    (50363, 12, 11, 11, None,
     "Beware... you're approaching Kraknaknork's room. Once you enter, you have only 5 minutes to kill him before he throws you out."),
]


def navigation():
    rows = []
    folder = "scripts/quests/the_rookie_guard/"
    shared = source(folder+"missions.lua")
    for action, mission, low, high, arrow, message, *extra in GUIDES:
        guards = [state(mission, low, maximum=high)]
        # Each shared road must select a single mission even before a
        # character has a saved value for any of the later missions.
        guards.extend(state(later, -1) for later in sorted({
            other for aid, other, *_ in GUIDES if aid == action and other > mission
        }))
        for index in {50314: [1], 50315: [2, 3], 50316: [4]}.get(action, []):
            guards.append(state(f"q115/catapult-{index}", 0))
        if mission == 7:
            guards.append(state("library_chest", 0))
        if mission == 10:
            guards.append(state("sarcophagus", extra[0] if extra else 0))
        sources = [shared, source("startup/tables/tile.lua")]
        if mission in SCRIPTS:
            sources.append(source(folder+f"mission{mission:02}_{SCRIPTS[mission]}.lua"))
        if arrow:
            sources.append(f"crystal:{PIN}:src/utils/utils_definitions.hpp:111")
        # One selector holds up to eight equivalent positions. Keep the
        # barn approach, tower entrances and relative returns individual.
        tiles = GUIDE_TILES[action]
        width = 1 if action in (50313, 50353, 50361) else 8
        for start in range(0, len(tiles), width):
            cell, *others = tiles[start:start+width]
            # The tower entrance also starts the flask step, even during
            # the tutorial cooldown. Its eastern tile is in early_world.
            if action == 50353 and cell == (32000, 32142, 7):
                continue
            options = {}
            if action == 50353:
                guards = [state(11, 1, 2)]
            elif action in (50358, 50361):
                # A message cooldown must never open a blocked path.
                guards = [state(mission, low, low, maximum=high, at_least=True)]
            else:
                options["state_operations"] = [{
                    "track": TRACK+"tutorial_delay",
                    "from": {"kind": "elapsed_at_least", "seconds": 4},
                    "effect": {"kind": "set_now"},
                }]
            if arrow:
                options["effects"] = {"magic": {"position": pos(arrow), "effect": 56}}
            if action == 50358:
                options["world_requirements"] = [{"position": pos((31977, 32150, 7)), "appearance": 12792}]
                options["teleport"] = pos((31977, 32155, 7))
            if action == 50361:
                options["teleport"] = pos((cell[0], cell[1]-1, cell[2]))
            name = f"guide-{action}-{mission:02}-{low}-{start+1:02}"
            if action == 50349:
                name += f"-{guards[-1]['minimum']}"
            row = world(mission, name, cell, None, guards, trigger="step_in",
                        text=message, sources=sources, **options)
            if others:
                row["selector"]["position_aliases"] = [pos(other) for other in others]
            rows.append(row)
    return rows


def inventory(identity, minimum=0, maximum=0):
    return [{"item": item(identity)["item"], "minimum": minimum, "maximum": maximum}]


def replacement_timer(track):
    return [{"track": TRACK + track,
             "from": {"kind": "elapsed_at_least", "seconds": 1},
             "effect": {"kind": "set_now"}}]


def dialogue():
    return [
        # Vascalir asks for confirmation before the catapult mission (topic 2), only fo
        # new questlines up to level 5; a started questline resumes at the same prompt
        # (Crystal 201189f8 npc/vascalir.lua:64-66, 212-235).
        npc("start", "yes", [state(2, -1, 1), state("questline", -1, 1)],
            "Fetch heavy stones from the barn and load two different rooftop catapults.",
            topic=2, minimum_level=1, maximum_level=5),
        npc("resume", "yes", [state(2, -1, 1), state("questline", 0, 1, maximum=1)],
            "Take heavy stones from the barn cellar and load two different catapults on the rooftops.",
            topic=2, sources=[
                "https://www.tibiawiki.com.br/index.php?title=The_Rookie_Guard_Quest&oldid=433575",
                source("npc/vascalir.lua:64-66"), source("npc/vascalir.lua:212-235")]),
        npc("defence", "yes", [state(2, 4, 5)], "Well done! Take this studded shield. Before I give you more equipment, I want to see how you fight. You have fought before, haven't you?",
            give=reward(3426)),
        npc("combat-help", "no", [state(2, 5), state(3, -1)],
            "Click a monster in the battle list to attack it. Are you ready to practise?",
            next_topic=31, sources=[source("npc/vascalir.lua:292-299")]),
        *[npc(name, "yes", [state(2, 5), state(3, -1)],
              "Wear your shield and kill five rats in the sewers. Watch out for narrow passages. Are you ready?",
              topic=topic, next_topic=32, sources=[source("npc/vascalir.lua:278-291")])
          for name, topic in (("rats-offer", 0), ("rats-after-help", 31))],
        npc("rats", "yes", [state(2, 5), state(3, -1, 1), state("rat_kills", 0)],
            "Defeat five rats in the sewers and report back. Check your quest log to count your kills.", topic=32),
        npc("rats-done", "yes", [state(3, 1, 2), state("rat_kills", 5), state(4, -1, 1)],
            "Here is your sabre. Ask Lily, south-west of here, for a mission.", give=reward(3273), experience=30),
        npc("herbs-offer", "mission", [state(4, 1)],
            "The hermit Hyacinth is too old to fetch fresh herbs from the village. Will you take him a sack?",
            speaker="lily", keywords=["mission", "yes"], next_topic=40, sources=[source("npc/lily.lua:82-107")]),
        npc("herbs", "yes", [state(4, 1, 2)],
            "Take these herbs north across the bridge and follow the eastern road to Hyacinth's mountain lab.", topic=40,
            speaker="lily", give=reward(12671)),
        npc("herbs-replace", "yes", [state(4, 2)],
            "Here you go, honey. I really appreciate your help.",
            speaker="lily", topic=42, give=reward(12671), inventory=inventory(12671),
            per_occurrence_mint=True, state_ops=replacement_timer("herb_replacement_at")),
        npc("herbs-delivered", "herbs", [state(4, 2, 3)], "Thank you for the fresh herbs! Would you like two small health potions?",
            speaker="hyacinth", take=(12671,)),
        npc("potions", "yes", [state(4, 3, 4)], "Here are your potions. I have another present for you. Do you have room?",
            speaker="hyacinth", give=reward(7876, 2)),
        npc("ring", "yes", [state(4, 4, 5)], "Wear this star ring on your finger. Return to Vascalir and offer your help.",
            speaker="hyacinth", give=reward(12669)),
        npc("home-brewed", "help", [state(4, 5, 6)],
            "The spider queen's web causes paralysis. I could make a trap from it. Dare you go into her lair and fetch a sample?"),
        npc("spider", "yes", [state(4, 6), state(5, -1, 1)],
            "Follow the path north to the spider lair. Don't fight the queen! Rub the blue greasy stones on yourself to hide your scent, then quickly collect a sample of her web."),
        npc("spider-done", "yes", [state(5, 3, 6), state(6, -1, 1)],
            "Take this studded armor. For boots, go to Tom the tanner and ask him for a mission.", give=reward(3378), experience=50),
        npc("wolf-offer", "mission", [state(6, 1)],
            "A poacher went to the wolves' den. Bring me a war wolf skin and I'll make you boots. Deal?",
            speaker="tom", keywords=["mission", "yes"], next_topic=60, sources=[source("npc/tom.lua:94-132")]),
        npc("wolf", "yes", [state(6, 1, 2)], "Go north-east to the wolf forest and look for the poacher in the den.", topic=60,
            speaker="tom"),
        npc("wolf-done", "yes", [state(6, 6, 7)], "I can use this hide. Report back to Vascalir.",
            speaker="tom", take=(12740,), give=reward(3552)),
        npc("library-offer", "yes", [state(6, 7), state(7, -1)],
            "Trolls set fire to the academy library. We need the book about the orc language. Are you ready to go?",
            next_topic=70, sources=[source("npc/vascalir.lua:440-480")]),
        npc("library-search", "yes", [state(6, 7), state(7, -1, 1), state("library_door", -1, 1)],
            "Take the northern academy stairs down to the vault. Look for the book in the large blue chest.", topic=70),
        npc("library-done", "yes",
            [state(7, 1, 2), state("library_chest", 1), state("library_door", -1, -1, maximum=1)],
            "Great job down there! Here is a platinum coin for you, worth 100 gold coins. Are you ready to stop the trolls?",
            take=(12675,), give=reward(3035), experience=100, inventory=inventory(12675, 1, 2147483647)),
        npc("library-lost", "yes",
            [state(7, 1, 2), state("library_chest", 1), state("library_door", -1, -1, maximum=1)],
            "The book was already burnt to ashes? That's too bad. Thanks for at least trying. Are you ready to stop the trolls?",
            experience=100, inventory=inventory(12675)),
        npc("bank", "yes", [state(7, 2), state(8, -1, 1)], "First, keep your gold safe. Go downstairs to Paulie and ask about saving."),
        npc("bank-done", "saving", [state(8, 1, 2)], "You can deposit your savings here. Return to Vascalir.",
            speaker="paulie"),
        npc("trolls", "yes", [state(8, 2), state(9, -1, 1)],
            "Search the northern ruins for the troll tunnel into the library. Use the trolls' tools to collapse it. Bring food and a potion!"),
        npc("trolls-report", "hi", [state(9, 8, 9)],
            "Welcome back! Great work in the tunnel. Would you like a helmet?",
            experience=50, sources=[source("npc/vascalir.lua:144-148")]),
        npc("trolls-done", "yes", [state(9, 9, 10)], "This brass helmet will protect your head. Come back when you are ready for your next mission.",
            give=reward(3354)),
        npc("tomb", "yes", [state(9, 10), state(10, -1, 1), state("unholy_crypt_door", 0, 1)],
            "Wear this garlic necklace to protect yourself from the undead. Go east to the graveyard and search the crypt for a bone with meat still on it.", give=reward(3083)),
        npc("tomb-report", "yes", [state(10, 1, 2), state("sarcophagus", 1)], "This bone is exactly what I needed. Would you like a sword?",
            take=(12674,), experience=150, inventory=inventory(12674, 1, 2147483647)),
        npc("tomb-lost", "yes", [state(10, 1, 2), state("sarcophagus", 1)],
            "Ah... well, if you lost that bone on the way, that's too bad. You can still have this old sword as reward, do you want it?",
            experience=80, inventory=inventory(12674)),
        npc("tomb-done", "yes", [state(10, 2, 3)], "Confirm again when you are ready to collect wasp poison.",
            give=reward(3264)),
        npc("wasp-empty-replace", "yes", [state(11, 1, maximum=2)],
            "No problem. Here's a new one. Try not to lose it again this time.",
            give=reward(12785), inventory=inventory(12785),
            per_occurrence_mint=True, state_ops=replacement_timer("wasp_flask_replacement_at")),
        npc("wasp-poison-reset", "yes", [state(11, 3, 1)],
            "Alright. Here is the empty flask to use on a dead wasp. Don't lose it this time!",
            topic=43, give=reward(12785), inventory=inventory(12784), per_occurrence_mint=True),
        npc("wasp-flask-use", "poison sample", [state(11, 2, 3)], "You collected wasp poison.",
            carried_item=item(12785)["item"], fresh_corpse=True, creature_target="oteryn:creature.wasp",
            per_occurrence_mint=True, take=(12785,), give=reward(12784),
            sources=[source("scripts/quests/the_rookie_guard/mission11_sweet_poison.lua:52-66")]),
        npc("wasp-poison", "yes", [state(11, 3, 4)], "Take this antidote. I also have a shield for you. Can you carry it?",
            take=(12784,), give=reward(7644), experience=150, inventory=inventory(12784, 1, 2147483647)),
        npc("wasp-reward", "yes", [state(11, 4, 5)], "Take this brass shield. Are you ready to vanquish Kraknaknork?",
            give=reward(3411)),
        npc("fortress-start", "yes", [state(11, 5), state(12, -1, 1), state("academy_door", -1, 1)],
            "Collect your bag from the academy basement near Paulie. Head south from the wasps' nest to the orc fortress. Use a disguise to get past the guards, distract them with the bone and pour the wasp poison into Kraknaknork's soup."),
        npc("berserker-trap", "tarantula trap", [state(12, 8, 9)], "Run to the lair while the guard is distracted.",
            carried_item=item(12788)["item"], creature_target="oteryn:creature.furious_orc_berserker",
            take=(12788,), sources=[source("scripts/quests/the_rookie_guard/mission12_into_fortress.lua:321-344")]),
        npc("victory", "yes", [state(12, 14, 15), state("questline", 1, 2), state("academy_door", 1, -1)],
            "Rookgaard is safe. Thank you for defeating Kraknaknork.", completes=True),
    ]


def outputs():
    return {
        "content/quests/world-callbacks/q115-rookie-guard.json": early_world() + fortress() + navigation(),
        "content/quests/npc-callbacks/q115-rookie-guard.json": dialogue(),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for path, rows in outputs().items():
        document = {"schema": 1, "callbacks": rows}
        if "/npc-callbacks/" in path:
            document["tracks"] = [
                {"key": TRACK + track, "quest": QUEST, "initial": 0, "min": 0,
                 "max": 9223372036854775807, "writable": True,
                 "sources": [source(citation)]}
                for track, citation in (
                    ("herb_replacement_at", "npc/lily.lua:138-172"),
                    ("wasp_flask_replacement_at", "npc/vascalir.lua:763-765"),
                )
            ]
        expected = json.dumps(document, indent=2) + "\n"
        target = ROOT / path
        if args.check:
            if target.read_text() != expected:
                raise SystemExit(f"Generated quest content differs: {path}")
        else:
            target.write_text(expected)
