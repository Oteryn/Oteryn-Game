"""Lower pinned source rooms' finite edits into the shared scene projection."""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
SOURCE = "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/scripts/quests/mintwallin_quest/actions_devil_helmet_lever.lua:1-23"


def position(x, y, floor=-14):
    return {"x": x, "y": y, "floor": floor}


def katana():
    door = position(32177, 32148, -11)
    landing = position(32178, 32148, -11)
    return {
        "key": "oteryn:quest-callback/katana-hidden-lever",
        "quest": "oteryn:quest.katana_quest",
        "trigger": "use",
        "selector": {"position": position(32182, 32145, -11), "unique": 30029,
                     "ordinal": 1, "action": None, "appearance": 2772},
        "lever": [2772, 2773], "reversible": True, "passages": [],
        "teleport": None, "storage": [], "offerings": [],
        "return_on_failure": False, "failure_message": None,
        "effects": {"scene": {
            "direct_close": True,
            "open": [{"position": door, "remove": 5107, "create": 5108, "passable": True}],
            "close": [{"position": door, "remove": 5108, "create": 5107, "passable": False}],
            "evacuate_close": [{"players_to": landing, "creatures_to": landing,
                                "all": True, "from": door}],
            "relocate_items_close": True,
        }},
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
                    "data-global/scripts/actions/rookgaard/katana_quest/katana_quest_lever.lua:6-28",
                    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
                    "data-global/scripts/actions/rookgaard/katana_quest/katana_quest_door.lua:6-19"],
    }


def serpentine():
    walls = [(x, y) for y in (32867, 32868) for x in (33148, 33149)]
    crystal = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
    return {
        "key": "oteryn:quest-callback/serpentine-tower-lever",
        "quest": "oteryn:quest.serpentine_tower_quest",
        "trigger": "use",
        "selector": {"position": position(33152, 32866, -8), "unique": None,
                     "action": 5633, "appearance": 2772},
        "lever": [2772, 2773], "reversible": True, "passages": [],
        "teleport": None, "storage": [], "offerings": [],
        "return_on_failure": False, "failure_message": None,
        "effects": {"scene": {
            "open": [
                {"position": position(x, y, -9), "remove": 2129, "create": None,
                 "passable": None, "allow_missing": True}
                for x, y in walls
            ],
            "close": [
                {"position": position(x, y, -9), "remove": None, "create": 2129,
                 "passable": False}
                for x, y in walls
            ],
            "evacuate_close": [
                {"from": position(x, y, -9), "players_to": position(x, 32869, -9),
                 "creatures_to": position(x, 32869, -9), "all": True}
                for x, y in walls
            ],
            "relocate_items_close": True,
        }},
        "sources": [
            crystal + "scripts/quests/others/actions_serpentine_tower_lever.lua:1-34",
            crystal + "startup/tables/lever.lua:79-83",
        ],
    }


def nightmare_documents():
    quest = "oteryn:quest.nightmare_outfits_quest"
    progress = "oteryn:quest-progress/quest/u7_9/nightmare_outfits/"
    script = "scripts/quests/dreamers_challenge_quest/actions_lever_nightmare.lua"
    # Exact untagged top-level sources in the committed native map. The portable
    # counterparts are the items that actions_documents.lua accepts on Use.
    for label, lever_xy, altar_xy, item, lines in (
        ("follower", (32837, 32221), (32836, 32221), 768, "17-31"),
        ("officer", (32833, 32224), (32833, 32225), 769, "55-69"),
        ("leader", (32836, 32229), (32837, 32229), 770, "37-54"),
    ):
        lever = position(*lever_xy)
        altar = position(*altar_xy)
        claim = progress + "document_" + label + "_claim"
        yield {
            "key": "oteryn:quest-callback/nightmare-document-" + label,
            "quest": quest, "trigger": "use",
            "selector": {"native": {"position": lever, "ordinal": 2, "appearance": 2772}},
            "lever": [2772, 2773], "reversible": False, "passages": [], "teleport": None,
            "storage": [
                {"track": progress + "outfits", "minimum": 4, "maximum": 5, "set": 4, "preserve": True},
                {"track": claim, "minimum": 0, "maximum": 0, "set": 1},
            ],
            "track_initials": {claim: 0},
            "offerings": [{"position": altar, "item": "oteryn:item.tibia.i3028", "count": 1}],
            "requires_world_admission": True,
            "return_on_failure": False, "failure_message": None,
            "effects": {
                "reset_after_ms": 4000, "magic": {"position": altar, "effect": 11},
                "scene": {"portable_output": True, "open": [
                    {"position": altar, "create": item, "passable": True},
                ], "close": []},
            },
            "sources": [
                "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/" + script + ":" + lines,
                "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/" + script + ":" + lines,
                "https://tibia.fandom.com/wiki/Dreamer%27s_Challenge_Quest/Spoiler#Creating_Documents",
                "https://www.tibiawiki.com.br/index.php?oldid=408832",
            ],
        }

def outlaw_camp():
    crystal = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
    ring = position(32613, 32220, -10)

    def callback(name, source, at, ordinal, uid, edits):
        return {
            "key": f"oteryn:quest-callback/outlaw-camp-{name}",
            "quest": "oteryn:quest.the_outlaw_camp_quest",
            "trigger": "use",
            "selector": {
                "position": at, "unique": uid, "appearance": 2772, "action": None,
                "native": {"position": at, "ordinal": ordinal, "appearance": 2772},
            },
            "lever": [2772, 2773], "reversible": False, "passages": [],
            "teleport": None, "storage": [], "offerings": [],
            "return_on_failure": False, "failure_message": None,
            "effects": {"scene": {"open": edits, "close": []}},
            "sources": [
                "https://tibia.fandom.com/wiki/The_Outlaw_Camp_Quest/Spoiler",
                crystal + f"scripts/quests/the_outlaw_camp/{source}.lua:1-18",
                crystal + "startup/tables/lever.lua:1011-1020",
            ],
        }

    def patch(at, remove, create, passable):
        return {"position": at, "remove": remove, "create": create, "passable": passable}

    transfer = callback("power-switch", "actions_power_switch", position(32594, 32212, -9),
                        1, 30032, [patch(position(32604, 32216, -9), 1271, None, None)])
    transfer["effects"]["scene"]["ground_move"] = {
        "from": position(32594, 32214, -9), "to": ring, "appearance": 3050,
    }
    transfer["effects"]["scene"]["open"][0]["allow_missing"] = True
    transfer["effects"]["scene"]["idle_turn"] = True
    transfer["effects"]["scene"]["retry_transfers"] = 2
    transfer["effects"] = {"magic": {"position": position(32594, 32214, -9), "effect": 11},
                           **transfer["effects"]}
    burn = callback("power-burn", "actions_power_burn", position(32616, 32222, -10),
                    2, 30033, [
        patch(position(32614, 32205, -10), 1270, None, None),
        patch(position(32614, 32206, -10), 1791, 1270, False),
        patch(ring, None, 2118, True),
        patch(position(32615, 32221, -10), None, 2118, True),
    ])
    burn["effects"]["scene"]["ground_conversion"] = True
    burn["effects"]["scene"]["idle_turn"] = True
    burn["effects"]["scene"]["retry_transfers"] = 2
    burn["offerings"] = [{"position": ring, "item": "oteryn:item.tibia.i3050", "count": 1}]
    burn["world_requirements"] = [{
        "position": position(32614, 32209, -10),
        "ground_stack": [{"item": "oteryn:item.tibia.i2523", "count": 1}],
    }]
    burn["requires_world_admission"] = True
    # The mechanism's receipt leaves existing Outlaw Treasure journal pins intact.
    burn["quest"] = "oteryn:quest.authored.outlaw_camp_power"
    burn["storage"] = [{
        "track": "oteryn:quest-progress/authored/outlaw-camp/power-burn",
        "minimum": 0, "maximum": 1, "set": 1,
    }]
    # A character without the track has not burned the generator yet.
    burn["track_initials"] = {"oteryn:quest-progress/authored/outlaw-camp/power-burn": 0}
    return [burn, transfer]


def generate():
    edits = [{"position": position(32592, y), "remove": None, "create": 1270, "passable": False}
             for y in (32105, 32106)]
    edits += [{"position": position(x, 32104), "remove": 1271, "create": None, "passable": None}
              for x in range(32593, 32602)]
    return {"schema": 1, "callbacks": [katana(), {
        "key": "oteryn:quest-callback/mintwallin-cyclops-scene",
        "quest": "oteryn:quest.mintwallin_cyclops_quest",
        "trigger": "use",
        "selector": {"position": position(32600, 32105), "unique": None,
                     "action": None, "appearance": 2772, "ordinal": 1},
        "lever": [2772, 2773], "reversible": False, "passages": [],
        "teleport": None, "storage": [], "offerings": [],
        "return_on_failure": False, "failure_message": None,
        "effects": {"scene": {"open": edits, "close": [], "remove_self": True}},
        "sources": [SOURCE,
            "https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/mintwallin_quest/actions_devil_helmet_lever.lua",
            "Committed native region-z14-x127-y125.b3: lever32600,32105,14 appearance2772 ordinal1; action30008 is not retained, so no legacy tag is invented."]
    }, *nightmare_documents(), *outlaw_camp(), serpentine()]}


if __name__ == "__main__":
    target = ROOT / "content/quests/native-scene-callbacks.json"
    raw = json.dumps(generate(), indent=2) + "\n"
    if "--check" in sys.argv:
        if target.read_text() != raw:
            raise SystemExit("stale native scene callbacks")
    else:
        target.write_text(raw)
