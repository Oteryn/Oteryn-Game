"""Generate the Global-backed Gunther and Marvin quest conversations."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CALLBACKS = ROOT / "content/quests/npc-callbacks/podzilla-rathleton.json"
OFFERS = ROOT / "content/quests/npc-offers/podzilla-rathleton.json"
ORAMOND = "oteryn:quest.oramond_quest"
VOTES = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points"
MAX_VOTES = 2147483647
SOURCES = {
    "podzilla": "https://tibia.fandom.com/wiki/Podzilla_Quest/Spoiler",
    "rathleton": "https://tibia.fandom.com/wiki/Rathleton_Quest/Spoiler",
}


def track(quest, name):
    return f"oteryn:quest-progress/{quest}/{name}"


def bound(key, minimum, maximum):
    return {"track": key, "minimum": minimum, "maximum": maximum}


def add(key, minimum, maximum, delta):
    return {"track": key, "from": {"kind": "between", "minimum": minimum, "maximum": maximum},
            "effect": {"kind": "add", "value": delta}}


def quest_key(quest):
    return f"oteryn:quest.authored.{quest}_quest"


def definition(quest, name, maximum):
    return {"key": track(quest, name), "quest": quest_key(quest), "initial": 0,
            "min": 0, "max": maximum, "writable": True, "sources": [SOURCES[quest]]}


def callback(quest, name, keywords, topic, next_topic, storage, reply, **effects):
    npc = {"podzilla": "gunther", "rathleton": "marvin"}[quest]
    return {"key": f"oteryn:quest-reward/{quest}/{name}", "quest": quest_key(quest),
            "npc": f"oteryn:npc.{npc}", "keywords": keywords, "topic": topic,
            "next_topic": next_topic, "requires_premium": True, "storage": storage,
            "take": [], "give": None, "outfit": None, "achievement": None,
            "reply": [reply], "sources": [SOURCES[quest]], **effects}


def offer(quest, keywords, topic, next_topic, storage, reply, **conditions):
    npc = {"podzilla": "gunther", "rathleton": "marvin"}[quest]
    return {"npc": f"oteryn:npc.{npc}", "keywords": keywords, "topic": topic,
            "next_topic": next_topic, "requires_premium": True, "storage": storage,
            "reply": [reply], **conditions}


def build():
    mission = {**bound(track("podzilla", "mission"), 0, 0), "set": 0}
    rank = track("rathleton", "rank")
    spent = track("rathleton", "votes-spent")

    def at_rank(minimum=0, maximum=4):
        return [{**bound(rank, minimum, maximum), "set": minimum, "preserve": True}]

    tracks = [definition("podzilla", "mission", 1), definition("rathleton", "rank", 4)]
    callbacks = [
        callback("podzilla", "accept", ["yes"], 1, 0, [{**mission, "set": 1}],
                 "Speak to Captain Seahorse about Gunther at the Edron ship."),
    ]
    offers = [
        offer("podzilla", ["mission", "adventurer"], 0, 1, [mission],
              "I saw a giant plant heading for the mainland. Will you help stop it?"),
        offer("podzilla", ["no"], 1, 0, [mission], "Very well."),
        offer("rathleton", ["voting"], 0, 1, at_rank(), "Ask me about a voting topic."),
    ]
    for title, minimum, maximum in [
        ("shortcut", 0, 0),
        ("shortcut or dungeon", 1, 1),
        ("shortcut, dungeon or boss", 2, 4),
    ]:
        offers.append(offer("rathleton", ["topic"], 1, 2, at_rank(minimum, maximum),
                            f"You can vote on a {title}."))

    topics = [
        ("shortcut", 0, [
            ("minotaurs", ["minotaur", "minotaurs"]),
            ("fungi", ["fungi"]),
            ("catacombs", ["catacomb", "catacombs"]),
        ]),
        ("dungeon", 1, [
            ("golems", ["golem", "golems"]),
            ("minotaurs", ["minotaur", "minotaurs"]),
            ("wrath", ["wrath", "wrath of evil"]),
        ]),
        ("boss", 2, [
            ("bullwark", ["bullwark"]),
            ("lisa", ["lisa"]),
            ("glooth-fairy", ["glooth fairy"]),
        ]),
    ]
    for index, (topic, minimum_rank, options) in enumerate(topics):
        selection_topic = 3 + index
        eligible = at_rank(minimum_rank)
        names = ", ".join(aliases[-1] for _, aliases in options)
        offers.append(offer("rathleton", [topic], 2, selection_topic, eligible,
                            f"Choose a {topic} option: {names}."))
        for option_index, (choice, aliases) in enumerate(options):
            quantity_topic = 10 + index * 6 + option_index * 2
            confirmation_topic = quantity_topic + 1
            option = f"{topic}-{choice}"
            label = aliases[-1]
            offers.extend([
                offer("rathleton", aliases, selection_topic, quantity_topic, eligible,
                      f"Say 1 to cast one vote for {label}."),
                offer("rathleton", ["1"], quantity_topic, confirmation_topic, eligible,
                      f"Do you want to cast one vote for {label}?"),
                offer("rathleton", ["no"], confirmation_topic, 0, eligible, "Very well."),
                offer("rathleton", ["yes"], confirmation_topic, 0, eligible,
                      "You have no votes to spend.", requires=[bound(VOTES, -1, 0)]),
            ])
            callbacks.append(callback(
                "rathleton", f"cast-{option}", ["yes"], confirmation_topic, 0, eligible,
                f"Your vote for {label} was recorded.",
                counter={"track": spent, "maximum": MAX_VOTES},
                participants=[{"quest": ORAMOND, "storage": [],
                               "state_ops": [add(VOTES, 1, MAX_VOTES, -1)]}],
            ))

    for index, (title, required) in enumerate([
        ("commoner", 50), ("inhabitant", 150), ("citizen", 300), ("squire", 500),
    ]):
        callbacks.append(callback(
            "rathleton", f"promote-{title}", ["promotion"], 0, 0,
            [{**bound(rank, index, index), "set": index + 1}],
            f"You have reached the rank of Rathleton {title.title()}.",
            requires=[bound(spent, required, MAX_VOTES)],
            achievement=f"oteryn:achievement/rathleton_{title}",
        ))

    return {
        CALLBACKS: {"schema": 1, "tracks": sorted(tracks, key=lambda row: row["key"]),
                    "callbacks": sorted(callbacks, key=lambda row: row["key"])},
        OFFERS: {"schema": 1, "offers": sorted(offers, key=lambda row: (
            row["npc"], row["topic"], row["keywords"], row["next_topic"]))},
    }


if __name__ == "__main__":
    for path, document in build().items():
        path.write_text(json.dumps(document, indent=2) + "\n")
