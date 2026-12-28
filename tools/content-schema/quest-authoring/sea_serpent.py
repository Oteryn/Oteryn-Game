#!/usr/bin/env python3
"""Generate the Sea Serpent callbacks and Captain Haba programme."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
SOURCE = f"crystal:{REVISION}:data-global/"
QUEST = "oteryn:quest.the_hunt_for_the_sea_serpent"
PREFIX = "oteryn:quest-progress/sea-serpent/"
NPC = "oteryn:npc.captain_haba"


def position(x, y, floor):
    return dict(x=x, y=y, floor=floor)


def item(number):
    return f"oteryn:item.tibia.i{number}"


def storage(track, low, high, set_to=0, **flags):
    return dict(track=PREFIX + track, minimum=low, maximum=high, set=set_to, **flags)


def callback(name, trigger, at, source, *, native=None, **fields):
    selector = dict(position=at, unique=None, action=None, appearance=None)
    if native:
        selector["position"] = None
        selector["native"] = dict(position=at, ordinal=native[0], appearance=native[1])
    return dict(
        key="oteryn:quest-callback/sea-serpent-" + name,
        quest=QUEST, trigger=trigger, selector=selector, lever=None,
        reversible=False, passages=[], teleport=None, storage=[], offerings=[],
        return_on_failure=False, failure_message=None,
        sources=[SOURCE + "scripts/quests/the_hunt_for_the_sea_serpent/" + source],
    ) | fields


def callbacks():
    crane = position(31942, 31041, -6)
    bait = callback(
        "bait", "use", crane, "actions_bait.lua:4-20", native=(1, 3496),
        requires_world_admission=True,
        storage=[storage("quest-line", 1, 1, preserve=True), storage("bait", 0, 0, 1)],
        item_on_target=dict(item=item(939), count=1, replacement=None, target_replacement=None,
                            selected_instance=True),
        failure_message="The bait is already set. Check the lookout telescope.",
        effects=dict(magic=dict(position=crane, effect=54)),
    )
    telescope = callback(
        "telescope", "use", position(31942, 31045, -2), "actions_bait.lua:22-82",
        native=(2, 938), native_rule=dict(kind="sea_serpent_telescope"),
        storage=[storage(track, lower, upper, preserve=True) for track, lower, upper in [
            ("quest-line", 1, 1), ("bait", 0, 1), ("direction", 0, 4),
            ("success-switch", 0, 1), ("access", 0, 1), ("observation", 0, 17),
        ]],
    )
    dives = [
        callback(
            name, "step_in", at, "movements_teleports.lua:5-36", native=(1, appearance),
            teleport=destination, storage=[storage("access", 1, 1, read_only=True)],
            return_on_failure=True, failure_message="You are not yet at the right spot.",
            admission=dict(head_equipment=dict(items=[item(n) for n in [5460, 11585, 13995]],
                                failure_message="You have to wear a helmet of the deep.")),
            effects=dict(teleport_effect=11),
        )
        for name, at, destination, appearance in [
            ("dive-north", position(31938, 31041, -6), position(31938, 31041, -8), 571),
            ("dive-south", position(31939, 31050, -6), position(31912, 31187, -9), 572),
        ]
    ]
    return dict(schema=1, callbacks=[bait, *dives, telescope])


def guard(track, value, op="eq"):
    return dict(kind="storage", track=PREFIX + track, op=op, value=value)


def set_track(track, value):
    return dict(kind="set", track=PREFIX + track, value=value)


def topic(value):
    return dict(kind="set_topic", value=value)


def npc_program():
    port = SOURCE + "npc/captain_haba.lua:76-140"
    sea = SOURCE + "npc/captain_haba_open_sea.lua:96-168"
    rules = []
    def rule(name, keywords, guards, reply, effects=(), *, source=port, **fields):
        rules.append(dict(
            key="oteryn:quest-npc/sea-serpent/" + name, quest=QUEST, npc=NPC,
            trigger="say", keywords=keywords, guards=guards,
            reply=[reply] if reply else [], effects=list(effects), sources=[source],
        ) | fields)

    ashore, aboard = guard("aboard", 0), guard("aboard", 1)
    rule("greet-ship-search", [], [aboard, guard("quest-line", 1)],
         "Ask me for instructions or say Svargrond when you want to return.",
         source=SOURCE + "npc/captain_haba_open_sea.lua:54-62", trigger="greet")
    rule("greet-ship-found", [], [aboard, guard("quest-line", 2)],
         "You found the spot. Put on your helmet and explore the caves.",
         source=SOURCE + "npc/captain_haba_open_sea.lua:54-62", trigger="greet")
    rule("hire", ["mission", "hunt"], [ashore, guard("fish", -1)],
         "Will you join my hunt for the sea serpent?", [topic(1)])
    rule("accept", ["yes"], [ashore, guard("fish", -1), dict(kind="level", op="ge", value=61),
                             dict(kind="premium", value=True)],
         "Bring me five fish for bait.", [set_track("fish", 1), topic(0)], topics=[1])
    for stage, (number, reply) in enumerate([
        (3578, "Bring me five northern pike next."),
        (3580, "Now bring me five green perch."),
        (7159, "Bring me five rainbow trout next."),
        (7158, "We have enough fish. Tell me when you're ready for the hunt."),
    ], 1):
        rule(f"fish-{stage}", ["bait"], [ashore, guard("fish", stage)], reply, [
            dict(kind="take_item", item=item(number), count=5), set_track("fish", stage + 1),
        ], inventory_failure_reply=["I need all five fish for this delivery."])
    rule("sail", ["mission", "hunt", "passage"], [ashore, guard("fish", 5)],
         "Ready to sail?", [topic(2)])
    for line in (-1, 1, 2):
        effects = [set_track("aboard", 1), topic(0),
                   dict(kind="teleport", position=position(31942, 31047, -6)),
                   dict(kind="magic_effect", effect="CONST_ME_TELEPORT")]
        if line == -1:
            effects.insert(0, set_track("quest-line", 1))
        rule(f"depart-{line + 1}", ["yes"], [ashore, guard("fish", 5), guard("quest-line", line)],
             "We're off to hunt the sea serpent.", effects, topics=[2])
    rule("instructions", ["instructions"], [aboard],
         "Buy bait and set it on the crane. Look through the telescope. Report straight, starboard, larboard, or speed to me.",
         source=sea)
    rule("bait-shop", ["bait"], [aboard], "Ask for a trade to buy bait for 50 gold.",
         source=SOURCE + "npc/captain_haba_open_sea.lua:173-183")
    rule("caves", ["caves"], [aboard, guard("quest-line", 2)],
         "Put on your helmet of the deep and take either dive point.", source=sea)
    for direction, word in enumerate(("straight", "starboard", "larboard", "speed"), 1):
        for correct in (True, False):
            rule(f"{word}-{'confirmed' if correct else 'missed'}", [word],
                 [aboard, guard("quest-line", 1), guard("direction", direction, "eq" if correct else "ne")],
                 "Course adjusted. Check the telescope again." if correct else "We've lost the trail. Look for another sighting.",
                 [set_track("direction", 0), set_track("success-switch", int(correct))], source=sea)
    rule("return", ["back", "svargrond", "passage", "trip", "hunt"], [aboard],
         "Ready to return to Svargrond?", [topic(4)], source=sea)
    rule("disembark", ["yes"], [aboard], "Back to port.", [
        set_track("aboard", 0), topic(0), dict(kind="teleport", position=position(32342, 31123, -6)),
        dict(kind="magic_effect", effect="CONST_ME_TELEPORT"),
    ], source=sea, topics=[4])
    return dict(schema=1, quest=QUEST, tracks=[
        dict(key=PREFIX + name, quest=QUEST, initial=minimum, min=minimum, max=maximum, sources=[source])
        for name, minimum, maximum, source in [
            ("fish", -1, 5, port), ("quest-line", -1, 2, port), ("aboard", 0, 1, sea),
            ("direction", 0, 4, sea), ("success-switch", 0, 1, sea),
        ]
    ], rules=rules)


def shop():
    return dict(
        npc=NPC, service="oteryn:service.quest.sea_serpent_bait",
        offers=[dict(
            item=dict(family="Item", key=item(939), revision="definition-r1"),
            direction="SellToPlayer", unit_price=50, count=1, sub_type=None,
            requirements=[dict(quest=QUEST, track=PREFIX + "aboard", initial=0, minimum=1, maximum=1)],
        )],
        sources=[SOURCE + "npc/captain_haba_open_sea.lua:176-185"],
    )


if __name__ == "__main__":
    for path, document in [
        ("content/quests/world-callbacks/sea-serpent.json", callbacks()),
        ("content/dialogues/quest-rules/quest-batch3-q115-sea-serpent.json", npc_program()),
    ]:
        (ROOT / path).write_text(json.dumps(document, indent=2) + "\n")
