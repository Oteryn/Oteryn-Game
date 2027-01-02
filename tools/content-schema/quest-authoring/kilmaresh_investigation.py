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


def island_missions(document):
    """Crystal NPCs, with the order and individual reports from Fandom 88780."""
    rules = document["rules"]
    tracks = document["tracks"]
    files = {
        "alyxo": "86f3cf5aa793d5ccffd14bdf35bda841bb00f8c3ce3352826b088f4f25c4b008",
        "kallimae": "f075d0e544783b1100e46f881467a54baba392e07ed57e35c8f279de200a66f3",
        "narsai": "f3f196c573ac1781e93586ed984c42bb5cf792db70d3a1d58039ebc6b2e42a59",
        "shimun": "99c6d1971c4b7c6b103d7b2db2da2e4a8c1e2b6036bcb41415fa9eac83d4ef1f",
        "tefrit": "4a62d6cdd45fd73e33c67291f9f0944ae578d326a277acc7c5b43118a2240c4b",
        "the_empress": "a4bfa77657f9382a61828946a9e4e2b34787ae41d39fa409a7ba0d2dcb5df26f",
        "yonan": "ab32c38fec7fc99be97b91ed19d79e64880c9ff955d58d8eee3504282f6e3848",
    }
    for npc, digest in files.items():
        document["source_files"].append(dict(path=f"data-global/npc/{npc}.lua",
                                             revision=REVISION, sha256=digest))

    def track(name, maximum, npc, lines):
        key = PREFIX + name
        tracks.append(dict(key=key, quest=QUEST, initial=0, min=0, max=maximum,
                           sources=source(f"data-global/npc/{npc}.lua", lines)))
        return key

    def exchange(npc, name, lines, keyword, guards, effects, reply, **extra):
        row = rule(name, f"data-global/npc/{npc}.lua", lines, keyword, guards, effects, reply, **extra)
        rules.append(row)
        return row

    def topic(value):
        return dict(kind="set_topic", value=value)

    def item(kind, number, count=1):
        row = dict(kind=kind, item=f"oteryn:item.tibia.i{number}", count=count)
        if kind == "item":
            row["op"] = "ge"
        if number == 2874:
            # Ink, not an empty vial. Crystal src/utils/utils_definitions.hpp:458.
            row["subtype"] = 18
        return row

    empress = "the_empress"
    favor = track("sixth/favor", 12, empress, "57-94")
    masks = track("sixth/four_masks", 15, empress, "57-69")
    statues = track("sixth/blessed_statues", 31, empress, "57-69")
    # Eshaya has advanced memories to 5. The three shards must still be carried.
    audience = exchange(empress, "audience", "57-69", "hi",
                        [storage(MEMORIES, 5), storage(favor, 0),
                         *(item("item", i) for i in (31354, 31355, 31356))],
                        [item("give_item", 31414), commit(favor, 1), commit(masks, 0),
                         commit(statues, 0), commit(MEMORIES, 6)],
                        "The evidence proves the ambassador's treason. Use this sceptre to bless the five statues of Fafnar in the catacombs.")
    audience.update(trigger="greet", keywords=["hi", "hello"])
    exchange(empress, "medal-offer", "76-80", "mission", [storage(favor, 10)],
             [topic(1)], "Did you take all the masks and enchant all the statues?")
    exchange(empress, "medal", "82-94", "yes", [storage(favor, 10)],
             [item("give_item", 31573), commit(favor, 11), topic(0)], "Thank you.", topics=[1])

    seer = "kallimae"
    ritual = track("set/ritual", 3, seer, "79-93")
    owl = track("nine/owl", 2, seer, "100-110")
    basin = track("eleven/basin", 2, seer, "116-127")
    blood = track("tem/bleeds", 1, seer, "100-127")
    boss = track("twelve/boss", 4, "alyxo", "75-121")
    lists = {
        "narsai": (31714, [(31335, 10), (10279, 2), (31332, 5)]),
        "shimun": (31715, [(31340, 1), (31336, 12), (2874, 5)]),
        "tefrit": (31716, [(10272, 5), (31329, 20), (31339, 25), (31330, 15)]),
        "yonan": (31717, [(9651, 3), (31325, 12), (31333, 10)]),
    }
    jobs = {npc: track("eighth/" + npc, 3, npc, "160-190" if npc == "yonan" else "79-110")
            for npc in lists}
    exchange(seer, "ritual-offer", "79-83", "mission", [storage(favor, 11)],
             [topic(1)], "Will you help gather the ingredients for a ritual?")
    exchange(seer, "ritual", "85-94", "yes", [storage(favor, 11)],
             [commit(ritual, 1), *(commit(key, 1) for key in jobs.values()), commit(favor, 12), topic(2)],
             "Ask Yonan, Narsai, Shimun and Tefrit for their lists.", topics=[1])
    for npc, (scroll, ingredients) in lists.items():
        job = jobs[npc]
        issue, deliver = ("160-173", "178-192") if npc == "yonan" else ("79-91", "96-111")
        exchange(npc, npc + "-offer", issue, "mission", [storage(job, 1)],
                 [topic(1)], "Can you gather the ingredients on my list?")
        tools = [item("give_item", 31613)] if npc == "yonan" else []
        exchange(npc, npc + "-list", issue, "yes", [storage(job, 1)],
                 [item("give_item", scroll), *tools, commit(job, 2), topic(2)],
                 "Here is my list. Bring me all the ingredients.", topics=[1])
        exchange(npc, npc + "-report", deliver, "mission", [storage(job, 2)],
                 [topic(3)], "Did you bring everything on my list?")
        delivery = exchange(npc, npc + "-deliver", deliver, "yes",
                            [storage(job, 2), *(item("item", *pair) for pair in ingredients)],
                            [*(item("take_item", *pair) for pair in ingredients), commit(job, 3), topic(4)],
                            "Thank you. This part of the ritual is complete.", topics=[3])
        if npc == "shimun":
            delivery["sources"] += source("src/utils/utils_definitions.hpp", "458")
    ready = [storage(key, 3) for key in jobs.values()] + [storage(owl, 0)]
    exchange(seer, "pilgrimage-offer", "100-104", "mission", ready,
             [topic(3)], "Did you help the residents gather their ingredients?")
    exchange(seer, "pilgrimage", "105-111", "yes", ready,
             [commit(owl, 1), topic(4)], "Seek the owl, the blood basin, the sun-marked goanna and the bleeding tree.", topics=[3])
    omens = [storage(owl, 2), storage(basin, 1), storage(blood, 1), item("item", 31428)]
    exchange(seer, "cordon-offer", "116-120", "mission", omens,
             [topic(5)], "Did you find all four omens?")
    exchange(seer, "cordon", "121-128", "yes", omens,
             [item("give_item", 31572), commit(boss, 1), commit(basin, 2), topic(6)],
             "Thank you. Here is your reward.", topics=[5])

    artist = "alyxo"
    demons = [track("twelve/" + name, 2, artist, "81-102")
              for name in ("bragrumol", "mozradek", "xogixath")]
    cultists = track("thirteen/fafnar", 301, artist, "115-136")
    kills = track("thirteen/cultists", 300, artist, "115-136")
    lyre = track("thirteen/lyre", 4, artist, "115-152")
    gift = track("thirteen/presente", 3, artist, "115-167")
    exchange(artist, "demons-offer", "75-80", "mission", [storage(boss, 1)],
             [topic(1)], "Could you kill three demons for me?")
    exchange(artist, "demons", "81-87", "yes", [storage(boss, 1)],
             [commit(boss, 2), *(commit(key, 1) for key in demons), topic(2)],
             "Defeat Bragrumol, Mozradek and Xogixath, then return to me.", topics=[1])
    slain = [storage(boss, 2), *(storage(key, 2) for key in demons)]
    exchange(artist, "demons-report", "94-98", "mission", slain,
             [topic(3)], "Have you defeated all three demons?")
    exchange(artist, "demons-confirm", "99-103", "yes", slain,
             [commit(boss, 3), topic(4)], "Thank you. I have another mission for you.", topics=[3])
    exchange(artist, "jobs-offer", "109-114", "mission", [storage(boss, 3)],
             [topic(5)], "Will you help me with three more tasks?")
    exchange(artist, "jobs", "115-122", "yes", [storage(boss, 3)],
             [commit(boss, 4), commit(cultists, 1), commit(lyre, 1), commit(gift, 1), topic(6)],
             "Defeat 300 Fafnar cultists, find a small tortoise for Narsai and retrieve the ivory lyre.", topics=[5])
    permission = exchange("moe", "lyre-permission", "104-111", "lyre", [storage(lyre, 1)],
                          [commit(lyre, 2)], "The lyre is hidden in a tomb west of Kilmaresh.")
    permission["keywords"].append("ivory lyre")
    for word, lines, number, guards, done, payment in [
        ("fafnar cultists", "128-137", 7, [storage(cultists, 1), storage(kills, 300)], commit(cultists, 301), []),
        ("lyre", "143-153", 9, [storage(lyre, 3), item("item", 31447)], commit(lyre, 4), [item("take_item", 31447)]),
        ("small tortoise", "158-168", 11, [storage(gift, 1), item("item", 31445)], commit(gift, 3), [item("take_item", 31445)]),
    ]:
        name = word.replace(" ", "-")
        exchange(artist, name + "-report", lines, word, guards, [topic(number)],
                 f"Have you finished the task concerning the {word}?")
        exchange(artist, name + "-confirm", lines, "yes", guards, [*payment, done, topic(number + 1)],
                 "Thank you.", topics=[number])

    assembled = track("regalia", 1, "yonan", "198-209")
    parts = (31572, 31573, 31574, 31575)
    ready = [storage(assembled, 0), *(item("item", i) for i in parts)]
    offer = exchange("yonan", "regalia-offer", "198-200", "the regalia of suon", ready,
                     [topic(5)], "Shall I combine the four pieces into the full insignia?")
    offer["keywords"].append("regalia of suon")
    exchange("yonan", "regalia", "201-209", "yes", ready,
             [*(item("take_item", i) for i in parts), item("give_item", 31576),
              commit(assembled, 1), topic(0)], "Well then, let me have a look.", topics=[5])


def build():
    has_ring = dict(kind="item", item=RING, count=1, op="ge")
    document = dict(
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


    # Fandom Kilmaresh Quest and Spoiler, opening requirements and Gifts for Moe.
    for row in document["rules"]:
        name = row["key"].split("/")[-1]
        if name in ("offer", "accept"):
            row["guards"].insert(0, dict(kind="premium", value=True))
        if name in ("moe-agreement", "moe-charged-ring"):
            row["keywords"].insert(0, "thief")
    island_missions(document)
    return document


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
