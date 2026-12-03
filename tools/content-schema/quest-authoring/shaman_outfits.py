"""Held source commissions for Chondur's staff and mask.

Publish both shards only once the live Shattered Isles route can earn the
Counterspell prerequisite. The generated rows are retained for validation.
"""

REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
SOURCE = f"crystal:{REVISION}:data-global/npc/chondur.lua"
QUEST = "oteryn:quest.outfit_and_addon_quests"
NPC = "oteryn:npc.chondur"
OUTFIT = "oteryn:outfit.shaman"
SHAMAN = "oteryn:quest-progress/quest/u7_8/shaman_outfits/"
SHATTERED = "oteryn:quest-progress/quest/u7_8/the_shattered_isles/"
STAGE = SHAMAN + "addon_staff_mask"
STAFF = SHAMAN + "mission_staff"
MASK = SHAMAN + "mission_mask"
JOURNAL = "oteryn:quest-progress/outfit_quest/default_start"


def gate(track, value, after=None, maximum=None):
    return {
        "track": track,
        "minimum": value,
        "maximum": value if maximum is None else maximum,
        "set": value if after is None else after,
        **({"preserve": True} if after is None else {}),
    }


def build():
    callbacks = []
    offers = []
    prerequisite = [
        {"track": SHATTERED + track, "minimum": value, "maximum": 2147483647}
        for track, value in (
            ("the_counterspell", 4), ("adjinn_in_love", 5), ("reputation_in_sabrehaven", 10)
        )
    ]

    def callback(name, words, topic, next_topic, storage, reply, lines, **effects):
        callbacks.append({
            "key": f"oteryn:quest-reward/shaman-{name}",
            "quest": QUEST,
            "npc": NPC,
            "keywords": words,
            "msg_contains": True,
            "topic": topic,
            "next_topic": next_topic,
            "storage": storage,
            "requires_outfits": [OUTFIT],
            "take": [],
            "give": None,
            "outfit": None,
            "achievement": None,
            "reply": reply,
            "sources": [f"{SOURCE}:{lines}"],
            **effects,
        })

    def offer(words, topic, next_topic, stage, reply, **requirements):
        offers.append({
            "npc": NPC,
            "keywords": words,
            "msg_contains": True,
            "topic": topic,
            "next_topic": next_topic,
            "storage": [gate(STAGE, stage)],
            "reply": reply,
            **requirements,
        })

    staff_addon = {"outfit": OUTFIT, "addons": 2}
    mask_addon = {"outfit": OUTFIT, "addons": 1}
    offer(["addon"], 0, 1, 0, [
        "The time has come, my child. I sense great spiritual wisdom in you and I shall grant you a sign of your progress, if you can fulfil my task."
    ], requires=prerequisite)
    offer(["task"], 1, 2, 0, [
        "Deep in the Tiquandian jungle a monster lurks which is seldom seen. It is the revenge of the jungle against humankind. ...",
        "This monster, if slain, carries a rare root called Mandrake. If you find it, bring it to me. Also, gather 5 of the voodoo dolls used by the mysterious dworc voodoomasters. ...",
        "If you manage to fulfil this task, I will grant you your own staff. Have you understood everything and are ready for this test?",
    ])
    callback("staff-accept", ["yes"], 2, 0, [
        gate(STAGE, 0, 1), gate(STAFF, 0, 1), gate(JOURNAL, 0, 1, maximum=1),
    ], ["Good! Come back once you found a mandrake and collected 5 dworcish voodoo dolls."],
        "77-82", requires=prerequisite)
    offer(["dworc voodoo doll", "mandrake"], 0, 5, 1, [
        "Have you gathered the mandrake and the 5 voodoo dolls from the dworcs?"
    ])
    callback("staff-hand-in", ["yes"], 5, 0, [
        gate(STAGE, 1, 2), gate(STAFF, 1, 2),
    ], ["I am proud of you, my child, excellent work. This staff shall be yours from now on!"],
        "91-106", requires=prerequisite, **hand_in(staff_addon, ((3002, 5), (5014, 1))))
    offer(["addon"], 0, 3, 2, [
        "You have successfully passed the first task. If you can fulfil my second task, I will grant you a mask like the one I wear. Will you listen to the requirements?"
    ])
    offer(["yes"], 3, 4, 2, [
        "The dworcs of Tiquanda like to wear certain tribal masks which I would like to take a look at. Please bring me 5 of these masks. ...",
        "Secondly, the high ape magicians of Banuta use banana staves. I would love to learn more about these staves, so please bring me 5 of them also. ...",
        "If you manage to fulfil this task, I will grant you your own mask. Have you understood everything and are ready for this test?",
    ])
    callback("mask-accept", ["yes"], 4, 0, [
        gate(STAGE, 2, 3), gate(MASK, 0, 1),
    ], [
        "Good! Come back once you have collected 5 tribal masks and 5 banana staves.",
        "I shall grant you a sign of your progress as shaman if you can fulfil my task.",
    ], "131-139", requires_addons=[staff_addon], forbids_addons=[mask_addon])
    offer(["banana staff", "tribal masks"], 0, 6, 3, [
        "Have you gathered the 5 tribal masks and the 5 banana staves?"
    ])
    callback("mask-hand-in", ["yes"], 6, 0, [
        gate(STAGE, 3, 4), gate(MASK, 1, 2),
    ], ["Well done, my child! I hereby grant you the right to wear a shamanic mask. Do it proudly."],
        "107-122", requires_addons=[staff_addon], **hand_in(mask_addon, ((3348, 5), (3403, 5))))
    for topic, stage in ((3, 2), (4, 2), (5, 1), (6, 3)):
        offer(["no"], topic, 0, stage, ["Maybe next time."])

    return {
        "content/quests/npc-callbacks/shaman-outfits.json": {
            "schema": 1,
            "callbacks": sorted(callbacks, key=lambda row: row["key"]),
        },
        "content/quests/npc-offers/shaman-outfits.json": {
            "schema": 1,
            "offers": sorted(offers, key=lambda row: (row["npc"], row["topic"], row["keywords"])),
        },
    }


def hand_in(addon, items):
    return {
        "take": [{"item": f"oteryn:item.tibia.i{item}", "count": count} for item, count in items],
        "addon_only": True,
        "outfit": addon,
        "forbids_addons": [addon],
        "achievement": "oteryn:achievement/way_of_the_shaman",
        "magic_effects": [{"effect": "CONST_ME_MAGIC_GREEN", "target": "player"}],
        "clear_topic_on_refusal": True,
        "failure_reply": ["You don't have the necessary items."],
    }
