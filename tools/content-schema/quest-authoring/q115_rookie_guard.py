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
    script = f"scripts/quests/the_rookie_guard/mission{mission:02}_{SCRIPTS[mission]}.lua"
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
              text="Take the pick from the chest and weaken all five supports."),
        world(9, "pick", (32059, 32132, 10), 12764,
              [state(9, 2, maximum=7), state("q115/tunnel-pick", 0, 1)],
              track_initials={TRACK+"q115/tunnel-pick": 0}, effects={"item_reward": reward(3456)}),
        world(9, "tunnel-exit", (32059, 32136, 9), None, [state(9, 7, 8)], trigger="step_in",
              text="The supports have given way. Return to Vascalir."),
        world(10, "sarcophagus", (32145, 32204, 10), 1992,
              [state(10, 1), state("sarcophagus", 0, 1)],
              effects={"item_reward": reward(12674)}, text="You found the bone."),
        world(11, "wasp-tower", (32000, 32142, 7), None, [state(11, 1, 2)], trigger="step_in",
              text="Use Vascalir's flask on a freshly killed wasp."),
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
             destination=(31985, 32158, 7), return_on_failure=True),
        step("fortress-gate-south", (31986, 32159, 7), [state(12, 4, 5)],
             destination=(31985, 32159, 7), return_on_failure=True),
        use("distract-guard", (31977, 32150, 7), 12792, [state(12, 5, 6)],
            item_on_target=tool(12674, target_remove=True), effects={"reset_after_ms": 120000},
            text="The guard is distracted. Descend into the kitchen.", experience=50),
        step("fortress-interior", (31977, 32149, 8), [state(12, 6, 7)]),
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
                         appearance=12796, destination=(*destination, 10), return_on_failure=True,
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
            "Use the greasy stone in the spider lair, then fetch a sample of the deeper chamber's web."),
        npc("spider-done", "yes", [state(5, 3, 6), state(6, -1, 1)],
            "Take this armor and ask Tom about the war wolf.", give=reward(3378), experience=50),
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
            "Find the troll tunnel. Take a pick from the chest and weaken the supports."),
        npc("trolls-report", "hi", [state(9, 8, 9)],
            "Welcome back! Great work in the tunnel. Would you like a helmet?",
            experience=50, sources=[source("npc/vascalir.lua:144-148")]),
        npc("trolls-done", "yes", [state(9, 9, 10)], "This brass helmet will protect your head. Come back when you are ready for your next mission.",
            give=reward(3354)),
        npc("tomb", "yes", [state(9, 10), state(10, -1, 1), state("unholy_crypt_door", 0, 1)],
            "Search the sarcophagus in the crypt and bring me the bone.", give=reward(3083)),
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
            "Collect the supplies from the academy chest and infiltrate the fortress."),
        npc("berserker-trap", "tarantula trap", [state(12, 8, 9)], "Run to the lair while the guard is distracted.",
            carried_item=item(12788)["item"], creature_target="oteryn:creature.furious_orc_berserker",
            take=(12788,), sources=[source("scripts/quests/the_rookie_guard/mission12_into_fortress.lua:321-344")]),
        npc("victory", "yes", [state(12, 14, 15), state("questline", 1, 2), state("academy_door", 1, -1)],
            "Rookgaard is safe. Thank you for defeating Kraknaknork.", completes=True),
    ]


def outputs():
    return {
        "content/quests/world-callbacks/q115-rookie-guard.json": early_world() + fortress(),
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
