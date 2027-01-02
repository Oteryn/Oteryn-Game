"""Generate the server's Royal Bounacean Advisor journal transitions."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.authored.royal_bounacean_advisor_outfits_quest"
TRACK = "oteryn:quest-progress/royal-bounacean-advisor/stage"
# The access track is separate from the published outfit journal. A preserved
# victory unlocks Kesar's report, which alone opens John's stage 3.
ACCESS = "oteryn:quest-progress/royal-bounacean-advisor/forest"
FOREST, SOUP, PRESERVED = 0, 1, 2
GALTHEN = "https://tibia.fandom.com/wiki/Adventures_of_Galthen_Quest/Spoiler"
STAG = "oteryn:quest-progress/crystalserver/quest/u15_20/the_order_of_the_stag/kings_council"
BOSS = "oteryn:creature.megasylvan_yselda"
# BR crosscheck: https://www.tibiawiki.com.br/index.php?curid=51952&oldid=430045
SOURCES = [
    "oteryn-authored:chosen-recipe:royal-bounacean-advisor-outfits-quest:authored-r1",
    "https://tibia.fandom.com/index.php?curid=94851&oldid=1151549",
]


def track():
    return {"key": TRACK, "initial": 0, "min": 0, "max": 5}


def access_track():
    return {"key": ACCESS, "initial": -1, "min": -1, "max": PRESERVED}


def death(stage, preserved, name):
    return {
        "transition": "oteryn:quest-transition/royal-bounacean-advisor/" + name,
        "creature": BOSS,
        "define_transition": True,
        "protected_victory": preserved,
        "room": [32601, 32486, 32633, 32509, 12],
        "effects": [{"track": TRACK, "default": 0,
                     "from": {"kind": "eq", "value": stage}, "set": stage if preserved else 1},
                    {"track": ACCESS, "default": -1,
                     "from": {"kind": "eq", "value": SOUP}, "set": PRESERVED if preserved else SOUP}],
        "sources": [*SOURCES, GALTHEN + "#Megasylvan_Yselda"],
    }


def reward(kind, addon):
    return [{"kind": kind, "look_type": look, "addon": addon} for look in [1436, 1437]]


def npc(alias, name, keyword, stage, reply, extra, effects):
    return {
        "key": f"oteryn:quest-npc/royal-bounacean-advisor/{alias}/{name}",
        "quest": QUEST, "npc": "oteryn:npc." + alias,
        "trigger": "say", "keywords": [keyword], "keyword_mode": "exact",
        "guards": [{"kind": "storage", "track": TRACK, "op": "eq", "value": stage}, *extra],
        "effects": [{"kind": "set", "track": TRACK, "value": stage + 1}, *effects],
        "reply": [reply], "sources": SOURCES, "completes": stage == 4,
    }


def write(path, payload):
    (ROOT / path).write_text(json.dumps(payload, indent=2) + "\n")


def forest_gate(name, x, y, target_x, target_y):
    def position(x, y):
        return {"x": x, "y": y, "floor": -10}

    row = {
        "key": f"oteryn:quest-callback/royal-bounacean-advisor/{name}",
        "quest": QUEST, "trigger": "step_in",
        "selector": {"position": position(x, y), "ordinal": 0,
                     "unique": None, "action": None, "appearance": None},
        "lever": None, "reversible": False, "passages": [], "storage": [], "offerings": [],
        "teleport": position(target_x, target_y), "minimum_level": 250,
        "return_on_failure": True, "failure_message": "You need at least level 250 to enter.",
        "effects": {"teleport_effect": 11},
        "sources": [
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/adventures_of_galthen/actions_yselda_entrances.lua:1-30",
        ],
    }


    if name == "forest-entry":
        row["storage"] = [{"track": ACCESS, "minimum": -1, "maximum": PRESERVED,
                           "set": FOREST, "at_least": True}]
        row["requires_world_admission"] = True
        row["requires_premium"] = True
        row["sources"].append("https://tibia.fandom.com/wiki/Royal_Bounacean_Advisor_Outfits_Quest")
    return row


def kettle_rows():
    # The map's kettle is the third top-level object, near the wiki marker.
    position = {"x": 32591, "y": 32484, "floor": -13}
    ingredients = [("bark", 36806, 10), ("fingers", 36805, 20), ("teeth", 36807, 2)]

    def row(name, storage):
        return {
            "key": f"oteryn:quest-callback/authored-royal-bounacean-advisor/kettle-{name}",
            "quest": QUEST, "trigger": "use",
            "selector": {"position": position, "ordinal": 2, "appearance": 11811},
            "reversible": False, "passages": [], "storage": storage, "offerings": [],
            "return_on_failure": False, "requires_world_admission": True, "requires_premium": True,
            "sources": [SOURCES[0], GALTHEN + "#Forest_of_Life",
                        "https://tibia.fandom.com/wiki/Soup_Kettle",
                        "content/world/placements/region-z13-x127-y126.b3:1#(32591,32484,13)"],
        }

    rows = []
    finish = [{"track": ACCESS, "minimum": FOREST, "maximum": FOREST, "set": SOUP}]
    for name, item, count in ingredients:
        key = f"oteryn:quest-progress/royal-bounacean-advisor/kettle-{name}"
        add = row(name, [{"track": key, "minimum": -1, "maximum": -1, "set": 1},
                         {"track": ACCESS, "minimum": FOREST, "maximum": FOREST,
                          "set": FOREST, "preserve": True}])
        add["item_on_target"] = {"item": f"oteryn:item.tibia.i{item}", "count": count,
                                 "selected_instance": True}
        rows.append(add)
        finish.append({"track": key, "minimum": 1, "maximum": 1, "set": 1, "preserve": True})
    rows.append(row("finish", finish))
    return sorted(rows, key=lambda callback: callback["key"])


def main():
    write("content/quests/world-callbacks/r4_royal_bounacean_advisor_kettle.json", {
        "schema": 1, "provenance": "authored", "callbacks": kettle_rows(),
    })
    write("content/quests/native-death-bindings/royal-bounacean-advisor.json", {
        "schema": 1, "runtime_enabled": True, "quest": QUEST, "tracks": [access_track(), track()],
        "rules": [death(0, False, "first-victory"), death(2, True, "preserved-victory")],
    })
    write("content/quests/world-callbacks/royal-bounacean-advisor.json", {
        "schema": 1,
        "callbacks": [
            forest_gate("forest-entry", 32424, 32500, 32405, 32497),
            forest_gate("forest-return", 32405, 32498, 32424, 32498),
        ],
    })
    rules = []
    for kesar in ["kesar_the_younger_day"]:
        rules.append(npc(kesar, "base", "yselda", 1,
                         "For what you did for Yselda, I name you a royal advisor of Bounac.",
                         [], reward("outfit", 0)))
        rules.append(npc(kesar, "council", "advisor", 4,
                         "Your place at my council is secure, advisor.",
                         [{"kind": "storage", "track": STAG, "op": "ge", "value": 1},
                          {"kind": "outfit", "look_type": 1436, "addon": 3}], []))
        report = npc(kesar, "saplings", "yselda", 2,
                     "Please also visit John, the Carpenter afterwards and tell him I sent you.",
                     [{"kind": "storage", "track": ACCESS, "op": "eq", "value": PRESERVED}], [])
        report["sources"] = [*SOURCES, GALTHEN + "#Transcript_Kesar"]
        rules.append(report)
    for john in ["john_bounac", "john_the_carpenter"]:
        rules.append(npc(john, "first-addon", "yselda", 3,
                         "You saved Yselda's children. Let me add something to your advisor's garb.",
                         [{"kind": "hourly_window", "start_minute": 45, "end_minute": 15},
                          {"kind": "outfit", "look_type": 1436, "addon": 0}], reward("outfit_addon", 1)))
    write("content/dialogues/quest-rules-supplemental/royal-bounacean-advisor.json", {
        "schema": 2, "program_key": "oteryn:quest-npc-program.royal-bounacean-advisor",
        "quest": QUEST, "tracks": [{**access_track(), "quest": QUEST, "sources": [*SOURCES, GALTHEN]},
                   {**track(), "quest": QUEST, "sources": SOURCES}],
        "rules": sorted(rules, key=lambda rule: rule["key"]),
    })


if __name__ == "__main__":
    main()
