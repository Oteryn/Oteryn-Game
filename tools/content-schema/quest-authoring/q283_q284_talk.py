"""Lower the existing Within the Tides and 20 Years a Cook briefings."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SHARD = "content/quests/definitions/quests-00200-00299.json"
OUTPUT = "content/quests/authored-bindings/q283-q284-talk.json"
COOK = "oteryn:quest.authored.20_years_a_cook_quest"
TIDES = "oteryn:quest.within_the_tides_quest"
LOST_BROTHER = "oteryn:quest-progress/quest/u10_80/the_lost_brother_quest"

ROUTES = {
    COOK: ("20_Years_a_Cook_Quest", "cheaty", "talk",
           "Find the Draccoon's hideout at the Venore dumpster."),
    TIDES: ("Within_the_Tides_Quest", "tarun", "asuri",
            "Investigate the palace and recover the three Asuri feathers."),
}


def binding(key, recipe, page, npc, keyword, reply):
    slug = key.removeprefix("oteryn:quest.")
    scope = "authored" if key == COOK else "chosen-source"
    track = f"oteryn:quest-progress/{scope}/{slug.removeprefix('authored.')}/s1"
    sources = [f"https://tibia.fandom.com/wiki/{page}/Spoiler", SHARD]
    stage = recipe["stages"][0]
    assert stage["key"] == "s1" and stage["kind"] == "talk"
    callback = {
        "key": f"oteryn:quest-reward/native-talk/{slug.removeprefix('authored.')}/s1",
        "quest": key,
        "npc": f"oteryn:npc.{npc}",
        "keywords": [keyword],
        "topic": 0,
        "next_topic": 0,
        "requires_premium": recipe["requirements"]["premium"],
        "storage": [{"track": track, "minimum": 0, "maximum": 0, "set": 1}],
        "take": [],
        "give": None,
        "outfit": None,
        "achievement": None,
        "reply": [reply],
        "sources": sources,
    }
    if key == TIDES:
        callback["requires"] = [{"track": LOST_BROTHER, "minimum": 3, "maximum": 3}]

    payload = json.dumps(recipe, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
    return {
        "quest": key,
        "recipe_sha256": hashlib.sha256(payload.encode()).hexdigest(),
        "tracks": [{"key": track, "initial": 0, "minimum": 0, "maximum": 1}],
        "stages": [{
            "key": "s1",
            "completes": False,
            "trigger": {"kind": "npc_dialogue", "callback": callback},
        }],
        "sources": sources,
    }


def build():
    definitions = {
        record["definition"]["identity"]["key"]: record["definition"]
        for record in json.loads((ROOT / SHARD).read_text())["records"]
    }
    quests = []
    for key, route in sorted(ROUTES.items()):
        definition = definitions[key]
        recipe = (definition["recipe"] if key == COOK
                  else definition["oteryn_recipe"]["payload"]["recipe"])
        quests.append(binding(key, recipe, *route))
    return json.dumps({"schema": 1, "quests": quests}, indent=2) + "\n"


if __name__ == "__main__":
    (ROOT / OUTPUT).write_text(build())
