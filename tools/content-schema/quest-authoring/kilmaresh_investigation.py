"""Lower Crystal's investigation and Ring of Secret Thoughts recovery."""
import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TARGET = ROOT / "content/dialogues/quest-rules-supplemental/q115-kilmaresh-investigation.json"
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
QUEST = "oteryn:quest.kilmaresh_quest"
PREFIX = "oteryn:quest-progress/crystalserver/kilmaresh/"
INVESTIGATION = PREFIX + "second/investigating"
RING_STAGE = PREFIX + "third/recovering"
RING_CHARGE = PREFIX + "fourth/moe"
RING_TIMER = PREFIX + "fourth/moe_timer"
MEMORIES = PREFIX + "fifth/memories"
MEMORY_SHARDS = PREFIX + "fifth/memories_shards"
RING = "oteryn:item.tibia.i31263"
CHARGED_RING = "oteryn:item.tibia.i31306"
FEATHERS = "oteryn:item.tibia.i31437"
ESHAYA = "data-global/npc/eshaya.lua"
AMBASSADOR = "data-global/npc/ambassador_of_rathleton.lua"
MOE = "data-global/npc/moe.lua"
LIBRARIAN = "data-global/npc/the_librarian.lua"


def source(path, lines):
    return [f"crystal:{REVISION}:{path}:{lines}"]


def storage(track, value):
    return dict(kind="storage", track=track, op="eq", value=value)


def commit(track, value):
    return dict(kind="set", track=track, value=value)


def rule(name, path, lines, keyword, guards, effects, reply, **extra):
    npc = Path(path).stem
    return dict(key=f"oteryn:quest-npc/kilmaresh-investigation/{name}",
                quest=QUEST, npc=f"oteryn:npc.{npc}", trigger="say",
                keywords=[keyword], guards=guards, effects=effects, reply=[reply],
                sources=source(path, lines), **extra)


def build():
    has_ring = dict(kind="item", item=RING, count=1, op="ge")
    return dict(
        schema=1, program_key="oteryn:quest-npc-program.kilmaresh-investigation", quest=QUEST,
        source_files=[
            dict(path=ESHAYA, revision=REVISION, sha256="0b84914661498605630d5e98bfb74579760e035d280e5395862c14b975e749db"),
            dict(path=AMBASSADOR, revision=REVISION, sha256="d19955a95e8a55c634f50326cde734050435a51582ce88f6a7f20e644b8ba705"),
            dict(path=MOE, revision=REVISION, sha256="966720ba80434ac1626cea5c9592f06c8c709132bd58802727e0c83bea515953"),
            dict(path=LIBRARIAN, revision=REVISION, sha256="79a2903e42ebd5f55b92ba0c9a4eb2e21778c4c6e4639d9221e936d04029a8dd"),
        ],
        tracks=[
            dict(key=track, quest=QUEST, initial=0, min=0, max=maximum, sources=source(path, lines))
            for track, maximum, path, lines in [
                (INVESTIGATION, 6, ESHAYA, "62-110"),
                (RING_STAGE, 3, ESHAYA, "100-128"),
                (RING_CHARGE, 5, AMBASSADOR, "65-69"),
                (RING_TIMER, 9223372036854775807, MOE, "74-78"),
                (MEMORIES, 6, ESHAYA, "131-140"),
                (MEMORY_SHARDS, 7, LIBRARIAN, "68-72"),
            ]
        ],
        rules=[
            rule("offer", ESHAYA, "62-68", "mission", [storage(INVESTIGATION, 0)],
                 [dict(kind="set_topic", value=1)], "Will you investigate the Rathleton ambassador for me?"),
            rule("accept", ESHAYA, "73-88", "yes", [storage(INVESTIGATION, 0)],
                 [commit(INVESTIGATION, 1), dict(kind="set_topic", value=0)],
                 "Search the ambassador's residence in eastern Issavi for evidence of his dealings with the cult.", topics=[1]),
            rule("recover-ring", ESHAYA, "92-104", "mission", [storage(INVESTIGATION, 5)],
                 [commit(INVESTIGATION, 6), commit(RING_STAGE, 1)],
                 "Recover the Ring of Secret Thoughts from Urmahlullu in the tomb south of Issavi."),
            rule("show-ring", ESHAYA, "115-122", "ring", [storage(RING_STAGE, 1), has_ring],
                 [commit(RING_STAGE, 2)], "Offer the ring to the ambassador so it can record his memories."),
            rule("give-ring", AMBASSADOR, "61-71", "present", [storage(RING_STAGE, 2), has_ring],
                 [dict(kind="take_item", item=RING, count=1), commit(RING_CHARGE, 1), commit(RING_STAGE, 3)],
                 "Thank you. I'll put your gift to good use."),
            rule("moe-agreement", MOE, "61-68", "help", [storage(RING_CHARGE, 1)],
                 [commit(RING_CHARGE, 2)], "Bring me ten sphinx feathers and I'll retrieve the ring."),
            rule("moe-feathers", MOE, "70-79", "feathers",
                 [storage(RING_CHARGE, 2), dict(kind="item", item=FEATHERS, count=10, op="ge")],
                 [dict(kind="take_item", item=FEATHERS, count=10), commit(RING_CHARGE, 3),
                  dict(kind="set_now_plus", track=RING_TIMER, value=3600)],
                 "Come back in an hour. I need to wait for a chance to get the ring."),
            rule("moe-charged-ring", MOE, "88-96", "ring",
                 [storage(RING_CHARGE, 3), dict(kind="storage_time", track=RING_TIMER, op="le")],
                 [dict(kind="give_item", item=CHARGED_RING, count=1), commit(RING_CHARGE, 4)],
                 "I've retrieved the ring. It's yours."),
            rule("librarian", LIBRARIAN, "61-73", "ring", [storage(RING_CHARGE, 4)],
                 [commit(MEMORIES, 1), commit(MEMORY_SHARDS, 0), commit(RING_CHARGE, 5)],
                 "Ask Faloriel for a hallucinogen. Wear the ring in the Temple of Bastesh to read its memories."),
            rule("report", ESHAYA, "131-141", "mission", [storage(MEMORIES, 4)],
                 [commit(MEMORIES, 5)], "Take your evidence to the Empress. She will receive you."),
        ],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    # regenerate_content.py passes the content root to every authoring tool.
    parser.add_argument("content", nargs="?")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    data = (json.dumps(build(), indent=2) + "\n").encode()
    if args.check:
        if (ROOT / TARGET).read_bytes() != data:
            raise ValueError("stale Kilmaresh investigation")
    else:
        (ROOT / TARGET).write_bytes(data)
