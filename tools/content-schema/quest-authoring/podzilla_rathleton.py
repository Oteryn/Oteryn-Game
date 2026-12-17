"""Generate Gunther's Podzilla acceptance dialogue alongside the native expedition."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CALLBACKS = ROOT / "content/quests/npc-callbacks/podzilla-rathleton.json"
OFFERS = ROOT / "content/quests/npc-offers/podzilla-rathleton.json"
QUEST = "oteryn:quest.authored.podzilla_quest"
NPC = "oteryn:npc.gunther"
SOURCE = "https://tibia.fandom.com/index.php?curid=106903&oldid=1106090"


def build():
    # Share the native expedition track and admission level with Captain Seahorse's route.
    bindings = ROOT / "content/quests/authored-bindings/podzilla.json"
    (quest,) = json.loads(bindings.read_text())["quests"]
    journey = next(track for track in quest["tracks"]
                   if track["key"] == "oteryn:quest-progress/podzilla/journey")
    gate = {"track": journey["key"], "minimum": 0, "maximum": 0, "set": 0}
    dialogue = {"npc": NPC, "requires_premium": True,
                "minimum_level": quest["admission"]["minimum_level"]}
    return {
        CALLBACKS: {
            "schema": 1,
            "tracks": [{"key": journey["key"], "quest": QUEST, "initial": journey["initial"],
                        "min": journey["minimum"], "max": journey["maximum"],
                        "writable": True, "sources": [SOURCE]}],
            "callbacks": [{
                "key": "oteryn:quest-reward/podzilla/accept", "quest": QUEST, **dialogue,
                "keywords": ["yes"], "topic": 1, "next_topic": 0,
                "storage": [{**gate, "set": 1}], "take": [], "give": None,
                "outfit": None, "achievement": None, "sources": [SOURCE],
                "reply": ["Speak to Captain Seahorse about Gunther at the Edron ship."],
            }],
        },
        OFFERS: {
            "schema": 1,
            "offers": [
                {**dialogue, "keywords": ["mission", "adventurer"], "topic": 0,
                 "next_topic": 1, "storage": [gate],
                 "reply": ["I saw a giant plant heading for the mainland. Will you help stop it?"]},
                {**dialogue, "keywords": ["no"], "topic": 1, "next_topic": 0,
                 "storage": [gate], "reply": ["Very well."]},
            ],
        },
    }


if __name__ == "__main__":
    for path, document in build().items():
        path.write_text(json.dumps(document, indent=2) + "\n")
