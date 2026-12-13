"""Generate the server's Royal Bounacean Advisor journal transitions."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.authored.royal_bounacean_advisor_outfits_quest"
TRACK = "oteryn:quest-progress/royal-bounacean-advisor/stage"
STAG = "oteryn:quest-progress/crystalserver/quest/u15_20/the_order_of_the_stag/kings_council"
BOSS = "oteryn:creature.megasylvan_yselda"
# BR crosscheck: https://www.tibiawiki.com.br/index.php?curid=51952&oldid=430045
SOURCES = [
    "oteryn-authored:chosen-recipe:royal-bounacean-advisor-outfits-quest:authored-r1",
    "https://tibia.fandom.com/index.php?curid=94851&oldid=1151549",
]


def track():
    return {"key": TRACK, "initial": 0, "min": 0, "max": 5}


def death(stage, preserved, name):
    return {
        "transition": "oteryn:quest-transition/royal-bounacean-advisor/" + name,
        "creature": BOSS,
        "define_transition": True,
        "protected_victory": preserved,
        "room": [32601, 32486, 32633, 32509, 12],
        "effects": [{"track": TRACK, "default": 0,
                     "from": {"kind": "eq", "value": stage}, "set": stage + 1}],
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

    return {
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


def main():
    write("content/quests/native-death-bindings/royal-bounacean-advisor.json", {
        "schema": 1, "runtime_enabled": True, "quest": QUEST, "tracks": [track()],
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
    for john in ["john_bounac", "john_the_carpenter"]:
        rules.append(npc(john, "first-addon", "yselda", 3,
                         "You saved Yselda's children. Let me add something to your advisor's garb.",
                         [{"kind": "hourly_window", "start_minute": 45, "end_minute": 15},
                          {"kind": "outfit", "look_type": 1436, "addon": 0}], reward("outfit_addon", 1)))
    write("content/dialogues/quest-rules-supplemental/royal-bounacean-advisor.json", {
        "schema": 2, "program_key": "oteryn:quest-npc-program.royal-bounacean-advisor",
        "quest": QUEST, "tracks": [{**track(), "quest": QUEST, "sources": SOURCES}],
        "rules": sorted(rules, key=lambda rule: rule["key"]),
    })


if __name__ == "__main__":
    main()
