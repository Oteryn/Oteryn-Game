"""Compile Crystal's Spirithunters actions and dialogue into fenced callbacks."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.spirithunters_quest"
TRACK = "oteryn:quest-progress/quest/u8_7/spirit_hunters/"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
ACTION = CRYSTAL + "scripts/quests/spirit_hunters/actions_magical_device.lua"
# Item 1979 positions/stack ordinals in the retained Edron graveyard. The
# device uses any matching gravestone here and does not consume the meter.
GRAVES = (
    (33188, 31688, -6, 2), (33190, 31691, -6, 1), (33192, 31688, -6, 1),
    (33196, 31691, -6, 1), (33197, 31687, -6, 1), (33202, 31689, -6, 1),
    (33203, 31677, -6, 1), (33203, 31682, -6, 1), (33203, 31687, -6, 1),
    (33204, 31688, -6, 1), (33205, 31680, -6, 2), (33210, 31670, -7, 1),
    (33215, 31667, -7, 2), (33217, 31661, -7, 1), (33219, 31671, -7, 2),
    (33223, 31665, -7, 1),
)


def item(appearance):
    return f"oteryn:item.tibia.i{appearance}"


def guard(track, minimum, maximum=None):
    return dict(track=TRACK + track, minimum=minimum, maximum=minimum if maximum is None else maximum)


def state(track, minimum, maximum=None, *, after=None):
    return {**guard(track, minimum, maximum), "set": minimum if after is None else after,
            **({"preserve": True} if after is None else {})}


def reply_row(npc, word, topic, next_topic, mission, reply):
    return dict(npc="oteryn:npc." + npc, keywords=[word], topic=topic, next_topic=next_topic,
                storage=[state("mission01", mission)],
                reply=[reply] if isinstance(reply, str) else reply)


def reward(npc, name, topic, before, after, reply, source, *, give=None, experience=None, **terms):
    row = reply_row(npc, "yes", topic, 0, before, reply)
    row.update(key="oteryn:quest-reward/spirithunters/" + name, quest=QUEST,
               storage=[state("mission01", before, after=after)], take=[],
               give=None if give is None else dict(item=item(give[0]), count=give[1], contents=[]),
               outfit=None, achievement=None, sources=[source])
    if experience is not None:
        row["experience"] = experience
    return {**row, **terms}


def offer(npc, word, topic, next_topic, mission, reply, *, requires=()):
    return {**reply_row(npc, word, topic, next_topic, mission, reply),
            **({"requires": list(requires)} if requires else {})}


def outputs():
    spectulus = CRYSTAL + "npc/spectulus.lua"
    sinclair = CRYSTAL + "npc/sinclair.lua"
    # Donor counters start at -1. The retained journal starts at zero.
    progress, samples = 3, 5
    final_requires = [guard(species + "_use", samples, 2147483647)
                      for species in ("ghost", "nightstalker", "souleater")]
    # The donor's Jack Future story has no executable predecessor here.
    # Keep the donor interview as the entry gate until that story is playable.
    offers = [
        offer("spectulus", "research", 0, 12, 0, "Are you ready to try out our new research equipment?"),
        offer("spectulus", "yes", 12, 13, 0, "Can you keep your nerve around ghosts?"),
        offer("spectulus", "yes", 13, 14, 0, "Have you encountered a ghost before?"),
        offer("spectulus", "yes", 14, 15, 0, "What do you know about collective apparitions?"),
        offer("spectulus", "collective apparitions", 15, 16, 0, "Shall I explain the task?"),
        offer("spectulus", "yes", 16, 17, 0, "Sinclair and I are studying ghosts. Ask me about our research when you're ready."),
        offer("spectulus", "research", 17, 18, 0, "Will you gather readings for our spirit cage?"),
        offer("spectulus", "research", 0, 19, 1, "Do you have the graveyard measurements?",
              requires=[guard("tomb_use", progress, 4)]),
        offer("spectulus", "research", 0, 0, 2, "While I analyse the measurements, I need you to test the spirit cage Sinclair developed. Ask him for the cage and use it on the remains of a common ghost so we can study its essence here at the academy."),
        offer("sinclair", "mission", 0, 1, 2, "Spectulus sent you. Would you like to test the spirit cage?"),
        offer("sinclair", "yes", 1, 2, 2, "Use the cage immediately after defeating a ghost. Are you ready?"),
        offer("sinclair", "mission", 0, 3, 3, "Did you capture a ghost?",
              requires=[guard("charm_use", 1)]),
        offer("sinclair", "research", 0, 4, 4, "Will you collect five more ghosts, five nightstalkers and five souleaters?"),
        offer("sinclair", "research", 0, 5, 5, "Are you ready to hand in your specimens?",
              requires=final_requires),
        offer("sinclair", "yes", 5, 6, 5, "I can pay you for the samples. Shall we finish?",
              requires=final_requires),
    ]
    wiki = "https://tibia.fandom.com/wiki/Spirithunters_Quest"
    # The offer schema has no sources field. The entry and meter share the wiki Premium gate.
    offers[0]["requires_premium"] = True
    rewards = [
        reward("spectulus", "issue-meter", 18, 0, 1,
               "Good. Take this wand - we call it a spirit meter - and go to the graveyard I have marked on your map and take a few measurements on the graves.",
               spectulus + ":271-275", give=(4049, 1),
               map_mark=dict(position=dict(x=33217, y=31670, floor=-7), kind="cross", text="Edron Graveyard"),
               requires_premium=True),
        reward("spectulus", "report-measurements", 19, 1, 2,
               "Let me see the spirit meter. Hmmm... those are grave news you bring - uhm, you know what I mean. But this is awesome! Now I know for sure that the calibration is only some short bursts of magically enhanced energy away.",
               spectulus + ":276-281", give=(3035, 5), experience=500, requires=[guard("tomb_use", progress, 4)]),
        reward("sinclair", "issue-cage", 2, 2, 3,
               "Good, now all you need to do is find a ghost, defeat it and catch its very essence with the cage. Once you have it, return to me and Spectulus and I will move it into our chamber device. Good luck, return to me as soon as you are prepared.",
               sinclair + ":93-97", give=(4050, 1)),
        reward("sinclair", "report-ghost", 3, 3, 4,
               ["Fascinating, let me see. ...", "Amazing! I will transfer this to our spirit chamber right about - now! ...", "Alright, the device is holding it. The magical barrier should be able to contain nearly 20 times the current load. That's a complete success! Spectulus, are you seeing this? We did it! ...", "Well, you did! You really helped us pull this off. Thank you!", "I doubt we will have much time to hunt for new specimens ourselves in the near future. If you like, you can continue helping us by finding and capturing more and different ghosts. Just talk to me to receive a new task."],
               sinclair + ":98-114", experience=500, achievement="oteryn:achievement/guinea_pig", requires=[guard("charm_use", 1)]),
        reward("sinclair", "accept-fieldwork", 4, 4, 5,
               ["Magnificent! Alright, we will at least need 5 caught ghosts. We will pay some more if you can catch 5 nightstalkers. Of course you will earn some more if you bring us 5 souleaters. ...", "I heard they dwell somewhere in that new continent - Zao? Well anyway, if you feel you've got enough, just return with what you've got and we will see. Good luck! ...", "Keep in mind that the specimens are only of any worth to us if the exact amount of 5 per specimen is reached. ...", "Furhtermore, to successfully bind Nightstalkers to the cage, you will need to have caught at least 5 Ghosts. To bind Souleaters, you will need at least 5 Ghosts and 5 Nightstalkers. ...", "The higher the amount of spirit energy in the cage, the higher its effective capacity. Oh and always come back and tell me if you lose your spirit cage."],
               sinclair + ":115-127"),
        reward("sinclair", "report-fieldwork", 6, 5, 6,
               "Alright, let us see how many ghosts you caught!",
               sinclair + ":131-143", give=(3035, 60), experience=10000,
               achievement="oteryn:achievement/afraid_of_no_ghost", requires=final_requires, completes=True),
    ]
    rewards[0]["sources"].extend([wiki + "/Spoiler#Mission_1 (Mapper Coords 129.193|123.182|7)", wiki])
    rewards[3]["sources"].append("https://tibia.fandom.com/wiki/Research_and_Development_Quest/Spoiler#Mission_2")
    rewards[5]["sources"].append(wiki + "/Spoiler#Mission_3")

    # Use the same bounded counter as the samples for distinct command receipts.
    # Replacing a missing cage leaves both the mission and captured specimens intact.
    replacement = reward("sinclair", "replace-cage", 0, 3, 3, "Here is another spirit cage.",
                         wiki + "/Spoiler#Mission_2", give=(4050, 1),
                         inventory=[dict(item=item(4050), minimum=0, maximum=0)],
                         counter=dict(track=TRACK + "cage_replacements", maximum=2147483647))
    replacement["keywords"] = ["lose"]
    replacement["storage"] = [state("mission01", 3, 5)]
    rewards.insert(3, replacement)

    for species, appearances in (("ghost", (5993,)), ("nightstalker", (9001, 9002)), ("souleater", (11675, 11676))):
        for appearance in appearances:
            base = dict(carried_item=item(4050), creature_target="oteryn:creature." + species,
                        corpse_target=dict(appearance=appearance, maximum_age_ms=10000 if species == "ghost" else 310000,
                                           advance_decay=True),
                        present=[dict(item=item(4050), count=1)])
            if species == "ghost":
                first = reward("sinclair", "first-ghost", 0, 3, 3, "The cage holds a ghost sample.", ACTION + ":17-26", **base)
                first["storage"] = [state("charm_use", 0, after=1), state("mission01", 3)]
                rewards.append(first)
            row = reward("sinclair", f"sample-{species}-{appearance}", 0, 5, 5,
                         f"The cage holds a {species} sample.", ACTION + ":17-40", **base,
                         counter=dict(track=TRACK + species + "_use", maximum=2147483647))
            # Preserve the original source counter range, and bind its advance
            # through the preserved mission gate.
            row["storage"] = [state("mission01", 5)]
            row["sources"].append(wiki + "/Spoiler#Mission_3")
            if species == "ghost":
                row["requires"] = [guard("charm_use", 1)]
            else:
                row["requires"] = final_requires[:1 if species == "nightstalker" else 2]
            rewards.append(row)

    callbacks = []
    for x, y, floor, ordinal in GRAVES:
        position = dict(x=x, y=y, floor=floor)
        selector = dict(position=position, ordinal=ordinal, appearance=1979, unique=None, action=None)
        storage = [{**state("tomb_use", 0, 3, after=1), "increment": True}, state("mission01", 1)]
        callbacks.append(dict(
            key=f"oteryn:quest-callback/spirithunters/measure-{x}-{y}", quest=QUEST, trigger="use",
            selector=selector, lever=None, reversible=False, passages=[], teleport=None, storage=storage,
            offerings=[], item_on_target=dict(item=item(4049), count=1, replacement=None,
                                             target_replacement=None, reusable=True, selected_instance=True),
            return_on_failure=False, failure_message=None, requires_world_admission=True,
            effects=dict(actor_relative_spawn=dict(creature="oteryn:creature.squidgy_slime", dx=1, dy=0),
                         player_speech="Slime seeps out of the gravestone."),
            sources=[ACTION + ":4-15", "content/world/placements/index.json"],
        ))
    return {
        "content/quests/npc-callbacks/spirithunters.json": dict(schema=1, tracks=[], callbacks=rewards),
        "content/quests/npc-offers/spirithunters.json": dict(schema=1, offers=offers),
        "content/quests/world-callbacks/spirithunters.json": dict(schema=1, callbacks=callbacks),
    }


if __name__ == "__main__":
    for path, data in outputs().items():
        (ROOT / path).write_text(json.dumps(data, indent=2) + "\n")
