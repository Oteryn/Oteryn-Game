"""Bind Rotem Valos and three retained Cartography 101 landmarks."""
import hashlib
import json

from engenc_asura_entry import DEFINITIONS, ROOT, read
from questpc_native_anchors import NativeAnchors

QUEST = "oteryn:quest.authored.cartography_101_quest"
SOURCE = "https://tibia.fandom.com/index.php?curid=75152&oldid=926495"
TRACK = "oteryn:quest-progress/cartography-101/survey"
MAP = "oteryn:item.tibia.i22107"
OUTPUT = "content/quests/authored-bindings/cartography-101.json"


def build(root):
    recipe = next(
        row["definition"]["recipe"] for row in read(root, DEFINITIONS)["records"]
        if row["definition"]["identity"]["key"] == QUEST
    )
    digest = hashlib.sha256(json.dumps(
        recipe, sort_keys=True, ensure_ascii=False, separators=(",", ":")
    ).encode()).hexdigest()
    witness = f"canonical:{DEFINITIONS}:sha256:{digest}"
    native = NativeAnchors(root)

    def stage(key, kind, callback, completes=False, alternatives=None):
        trigger = {"kind": kind, "callback": callback}
        if alternatives:
            trigger["alternatives"] = alternatives
        return dict(key=key, completes=completes, trigger=trigger)

    def storage(before, after):
        return dict(track=TRACK, minimum=before, maximum=before, set=after)

    def dialogue(key, word, topic, next_topic, guard, reply):
        return dict(
            key=f"oteryn:quest-reward/cartography-101/{key}", quest=QUEST,
            npc="oteryn:npc.rotem_valos", keywords=[word], topic=topic, next_topic=next_topic,
            storage=[guard], reply=[reply], take=[], give=None, outfit=None,
            achievement=None, sources=[SOURCE], requires_premium=True,
        )

    offer = dialogue("offer", "map", 0, 10201, dict(storage(0, 0), preserve=True),
                     "Will you help the guild chart three landmarks?")
    issue = dialogue("issue", "yes", 10201, 0, storage(0, 1),
                     "Take this map. Survey the Asura Palace, the Dryad Gardens and the Blood Shrine.")
    issue["give"] = dict(item=MAP, count=1)
    stages = [stage("s1", "npc_dialogue", offer, alternatives=[issue])]
    landmarks = [
        ("asura-palace", (32953, 32685, 7), [923], 0),
        ("dryad-gardens", (33226, 32012, 9), [10113, 310, 5661], 0),
        ("blood-shrine", (32999, 31611, 11), [600], 0),
    ]
    for number, (name, (x, y, floor), stack, ordinal) in enumerate(landmarks, 2):
        pos = dict(x=x, y=y, floor=-floor)
        native.require(pos, stack)
        appearance = stack[ordinal]
        stages.append(stage(f"s{number}", "map_use", dict(
            key=f"oteryn:quest-callback/cartography-101/{name}", quest=QUEST,
            trigger="use", selector=dict(
                position=pos, appearance=appearance, unique=None, action=None,
                native=dict(position=pos, ordinal=ordinal, appearance=appearance),
            ),
            storage=[storage(number - 1, number)], requires_world_admission=True,
            admission=dict(premium=True), lever=None, reversible=False, passages=[],
            teleport=None, offerings=[], return_on_failure=False, failure_message=None,
            success_message="You mark this landmark on your map.",
            item_on_target=dict(item=MAP, count=1, reusable=True),
            sources=[SOURCE, witness],
        )))
    finish = dialogue("report", "map", 0, 0, storage(4, 5),
                      "You have surveyed all three landmarks. Thank you for helping the guild.")
    finish["achievement"] = "oteryn:achievement/cartography_101"
    stages.append(stage("s5", "npc_dialogue", finish, completes=True))
    return dict(schema=1, quests=[dict(
        quest=QUEST, recipe_sha256=digest, sources=[SOURCE, witness],
        admission=dict(minimum_level=0, premium=True),
        tracks=[dict(key=TRACK, initial=0, minimum=0, maximum=5)], stages=stages,
    )])


if __name__ == "__main__":
    (ROOT / OUTPUT).write_text(json.dumps(build(ROOT), indent=2) + "\n")
