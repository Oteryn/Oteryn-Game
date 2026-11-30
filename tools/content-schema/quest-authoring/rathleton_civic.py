"""Generate Rathleton's civic election and native quest callbacks."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.authored.rathleton_quest"
ORAMOND = "oteryn:quest.oramond_quest"
PREFIX = "oteryn:quest-progress/rathleton/"
RIGHTS = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points"
MAX = 2147483647
NPC = "oteryn:npc.marvin"
SOURCES = [
    "https://www.tibiawiki.com.br/index.php?curid=33732&oldid=386889",
    "https://tibia.fandom.com/index.php?curid=68051&oldid=1141625",
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/marvin.lua:58-84",
]
MOVEMENT = [
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/movements/oramond/voting_oramond.lua:1-29",
    "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:data-otservbr-global/scripts/movements/oramond/voting_oramond.lua:1-29",
]
TOPICS = [
    ("shortcut", 0, ["minotaur", "catacombs", "fungi"]),
    ("dungeon", 1, ["minotaur", "wrath", "golem"]),
    ("boss", 2, ["glooth fairy", "bullwark", "lisa"]),
    ("raid", 3, ["minotaurs", "mechanical creatures", "wild life"]),
]
RANKS = [("Commoner", 50), ("Inhabitant", 150), ("Citizen", 300), ("Squire", 500)]
AMOUNTS = [1, 10, 50, 100, 150, 200, 500]
REWARD = "oteryn:quest-reward/rathleton/"
ROUTE = "oteryn:quest-callback/rathleton/"


def write(path, value):
    (ROOT / path).write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def storage(track, low, high, value):
    return dict(track=track, minimum=low, maximum=high, set=value)


def operation(track, low, high, kind, **values):
    return dict(track=track, **{"from": dict(kind="between", minimum=low, maximum=high)},
                effect=dict(kind=kind, **values))


def callback(key, reply, **effects):
    # Confirmations are selected by the native Marvin dialogue with its bound topic.
    return dict(key=key, quest=QUEST, npc=NPC, keywords=["yes"], topic=413,
                next_topic=0, requires_premium=True, storage=[], take=[], give=None,
                outfit=None, achievement=None, reply=[reply], sources=SOURCES, **effects)


def position(at):
    x, y, z = at
    return dict(x=x, y=y, floor=-z)


def route(key, start, appearance, ordinal, end, *, failure=False):
    return dict(key=key, quest=QUEST, trigger="step_in", selector=dict(
        position=position(start), appearance=None, unique=None, action=None,
        native=dict(position=position(start), appearance=appearance, ordinal=ordinal)),
        lever=None, reversible=False, passages=[], teleport=position(end),
        storage=[], offerings=[], return_on_failure=failure, failure_message=None,
        effects=dict(scripted_teleport=True), sources=MOVEMENT + SOURCES)


def main():
    callbacks = []
    ballots = []
    for topic, rank, options in TOPICS:
        for choice in options:
            for amount in AMOUNTS:
                key = f"{REWARD}ballot/{topic}/{choice.replace(' ', '-')}/{amount}"
                payload = callback(key, f"Your {amount} vote(s) for {choice} were counted.",
                    state_ops=[operation(PREFIX + "spent", 0, MAX - amount,
                                                        "add", value=amount)],
                    participants=[dict(quest=ORAMOND, storage=[], state_ops=[
                        operation(RIGHTS, amount, MAX, "add", value=-amount)])])
                payload["requires"] = [dict(track=PREFIX + "rank", minimum=rank, maximum=4)]
                callbacks.append(payload)
                ballots.append(dict(transition=key, topic=topic, choice=choice, amount=amount))
    start = callback(REWARD + "journal", "You can now check your civic rank in the quest log.")
    start["storage"] = [storage(PREFIX + "journal", 0, 0, 1)]
    callbacks.append(start)
    for rank, (title, threshold) in enumerate(RANKS, 1):
        promotion = callback(REWARD + title.lower(), f"You have been promoted to {title}.")
        promotion.update(storage=[storage(PREFIX + "rank", rank - 1, rank - 1, rank)],
            requires=[dict(track=PREFIX + "spent", minimum=threshold, maximum=MAX)],
            achievement="oteryn:achievement/rathleton_" + title.lower(), completes=rank == 4)
        callbacks.append(promotion)
    tracks = [dict(key=PREFIX + key, quest=QUEST, initial=0, min=0, max=bound, writable=True, sources=SOURCES)
              for key, bound in [("rank", 4), ("spent", MAX), ("journal", 1)]]
    write("content/quests/npc-callbacks/rathleton-civic.json",
          dict(schema=1, tracks=tracks, callbacks=callbacks))

    shortcuts = [
        ("minotaur", (33701, 31948, 5), 15046, 0),
        ("catacombs", (33392, 32086, 10), 21046, 1),
        ("fungi", (33666, 31948, 11), 15593, 1),
    ]
    dungeon = [
        ("minotaur", (31254, 32604, 9)),
        ("wrath", (33459, 31715, 9)),
        ("golem", (31061, 32605, 9)),
    ]
    routes = []
    gates = []
    for choice, source, appearance, ordinal in shortcuts:
        key = ROUTE + "shortcut/" + choice
        routes.append(route(key, source, appearance, ordinal, (33664, 31878, 5)))
        gates.append(dict(transition=key, topic="shortcut", choice=choice))
    for choice, destination in dungeon:
        key = ROUTE + "dungeon/" + choice
        # AID 42628 is absent from the retained map. Use the east end of
        # Marvin's ground-floor corridor and the exact donor destinations.
        routes.append(route(key, (33667, 31878, 5), 409, 0, destination))
        gates.append(dict(transition=key, topic="dungeon", choice=choice))
    factory = route(ROUTE + "factory/citizen", (33651, 31942, 7), 8290, 0,
                    (33652, 31942, 7), failure=True)
    factory.update(storage=[
        dict(storage(PREFIX + "rank", 3, 4, 3), read_only=True),
    ], track_initials={PREFIX + "rank": 0})
    routes.append(factory)
    write("content/quests/world-callbacks/rathleton-civic.json",
          dict(schema=1, callbacks=routes))
    write("content/encounters/world-changes/rathleton-civic.json", dict(
        key="rathleton", period_seconds=14 * 86400, quest=QUEST, npc=NPC, rights=RIGHTS,
        rank_track=PREFIX + "rank", spent_track=PREFIX + "spent", journal_track=PREFIX + "journal",
        journal_transition=REWARD + "journal", ballots=ballots, routes=gates,
        topics=[dict(key=key, rank=rank, choices=choices) for key, rank, choices in TOPICS],
        ranks=[dict(title=title, threshold=threshold, transition=REWARD + title.lower())
               for title, threshold in RANKS],
    ))

    owner_path = "content/encounters/world-changes/owner-catalogue.json"
    owner_catalogue = json.loads((ROOT / owner_path).read_text())
    owner = next(entry for entry in owner_catalogue["entries"] if entry["key"] == "rathleton")
    owner["reason"] = "Marvin, ranks, shared results, shortcut and dungeon routes are bound. Boss and raid outcomes have no live encounter variant binding."
    owner["missing_facts"] = ["Native boss and factory raid variant membership for the elected outcomes."]
    write(owner_path, owner_catalogue)

    roots_path = "content/quests/npc-callbacks/oramond-native-roots.json"
    roots = json.loads((ROOT / roots_path).read_text())
    report = next(row for row in roots["callbacks"] if row["key"].endswith("/native-roots-report"))
    source = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/npc/chavis.lua:78-96"
    if source not in report["sources"]:
        report["sources"].append(source)
    report["reply"] = ["Thank you for the five marked roots. You earned one Rathleton voting right. The next route opens one day after you started this one."]
    report["state_ops"] = [operation(RIGHTS, -1, MAX - 1, "add_at_least", value=1, minimum=1)]
    write(roots_path, roots)

    shared_path = "content/quests/shared-reward-callbacks.json"
    shared = json.loads((ROOT / shared_path).read_text())
    rights = next(track for track in shared["tracks"] if track["key"] == RIGHTS)
    rights["writable"] = True
    write(shared_path, shared)


if __name__ == "__main__":
    main()
