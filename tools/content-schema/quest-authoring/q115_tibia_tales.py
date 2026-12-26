"""Generate the Tibia Tales Spider Cult and Jack transitions from the pinned source bindings."""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.tibia_tales"
TRACK = "oteryn:quest-progress/quest/u8_1/tibia_tales/against_the_spider_cult"
START = "oteryn:quest-progress/quest/u8_1/tibia_tales/default_start"
NPC = "oteryn:npc.daniel_steelsoul"
PREFIX = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
DANIEL = PREFIX + "npc/daniel_steelsoul.lua:67-75,175-182"
DESTROY = PREFIX + "scripts/lib/register_actions.lua:238,255-322"


def state(track, minimum, maximum, value, **options):
    return dict(track=track, minimum=minimum, maximum=maximum, set=value, **options)


def position(x, y, floor):
    return dict(x=x, y=y, floor=floor)


def item(appearance):
    return f"oteryn:item.tibia.i{appearance}"


def upsert(shard, field, rows, identity):
    write_rows(ROOT / "content/quests" / shard / "tibia-tales.json", field, rows, identity)


def write_rows(path, field, rows, identity):
    document = json.loads(path.read_bytes())
    additions = {identity(row): row for row in rows}
    document[field] = [row for row in document[field] if identity(row) not in additions]
    document[field].extend(additions.values())
    document[field].sort(key=identity)
    path.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n")


def spider_cult():
    engine = (ROOT / "crates/gameplay/dispatch-house/src/gameplay_transport/house_furnishing.rs").read_text()
    weapons = re.search(r"const DESTROY_WEAPONS: &\[u32\] = &\[(.*?)\];", engine, re.S)
    if weapons is None:
        raise ValueError("Missing the existing weapon destruction catalogue")
    weapon, *alternatives = [item(value) for value in re.findall(r"\d+", weapons[1])]
    callbacks = []
    for x, y in [(33178, 31862), (33173, 31869), (33188, 31868), (33178, 31873)]:
        at = position(x, y, -12)
        callbacks.append(dict(
            key=f"oteryn:quest-callback/tibia-tales/spider-egg-{x}-{y}",
            quest=QUEST, trigger="use", requires_world_admission=True,
            selector=dict(position=at, ordinal=1, unique=None, action=None, appearance=233),
            lever=None, reversible=False, passages=[], teleport=None, offerings=[],
            storage=[state(TRACK, 1, 4, 1, increment=True)],
            item_on_target=dict(
                item=weapon, alternatives=alternatives, count=1, replacement=None,
                target_replacement=None, reusable=True, selected_instance=True,
            ),
            effects=dict(
                transform=234, magic=dict(position=at, effect=3),
                weapon_destruction=dict(position=position(33181, 31869, -12),
                                        creature="oteryn:creature.giant_spider"),
            ),
            return_on_failure=False, failure_message=None, sources=[DESTROY],
        ))
    by_key = lambda row: row["key"]
    upsert("world-callbacks", "callbacks", callbacks, by_key)
    upsert("npc-callbacks", "tracks", [
        dict(writable=True, key=TRACK, quest=QUEST, initial=0, min=0, max=2147483647, sources=[DANIEL]),
    ], by_key)
    common = dict(quest=QUEST, npc=NPC, next_topic=0, take=[], outfit=None,
                  achievement=None, sources=[DANIEL])
    prefix = "oteryn:quest-reward/tibia-tales/spider-cult-"
    upsert("npc-callbacks", "callbacks", [
        dict(common, key=prefix + "accept", keywords=["yes"], topic=1, give=None,
             storage=[state(TRACK, 0, 0, 1), state(START, 0, 1, 1, at_least=True)],
             reply=["Head to the orc lair southwest of Edron and destroy the spider eggs."]),
        dict(common, key=prefix + "report", keywords=["mission"], topic=0,
             give=dict(item=item(814), count=1), storage=[state(TRACK, 5, 5, 6)],
             reply=["You destroyed the eggs. Here is the reward I promised."]),
    ], by_key)
    upsert("npc-offers", "offers", [
        dict(npc=NPC, keywords=["mission"], topic=0, next_topic=1,
             storage=[state(TRACK, 0, 0, 0, preserve=True)],
             reply=["The orcs are breeding giant spiders. Will you destroy their eggs?"]),
    ], lambda row: (row["npc"], tuple(row["keywords"]), row["topic"], row["next_topic"]))


JACK = "oteryn:quest-progress/quest/u8_7/jack_future_quest/"
LINE = JACK + "quest_line"
SEA = "oteryn:quest-progress/quest/u8_54/sea_of_light/questline"
KITS = [
    (2775, 2374, "red cushioned chair"),
    (2797, 2979, "globe"),
    (2799, 3485, "telescope"),
    (2800, 2998, "rocking horse"),
    (2805, 2904, "large amphora"),
]
KIT_SOURCE = PREFIX + "scripts/actions/other/construction_kits.lua:60-114"


def jack_journey():
    tracks, world, callbacks, offers = [], [], [], []

    def source(npc, lines):
        return PREFIX + f"npc/{npc}.lua:{lines}"

    def flag(name, evidence, maximum=1, initial=0):
        tracks.append(dict(writable=True, key=JACK + name, quest=QUEST, initial=initial,
                           min=initial, max=maximum, sources=[evidence]))

    def requirement(track, value):
        return dict(track=track, minimum=value, maximum=value)

    def offer(npc, keywords, topic, next_topic, stage, reply, requires=()):
        offers.append(dict(npc=f"oteryn:npc.{npc}", keywords=keywords, topic=topic,
                           next_topic=next_topic,
                           storage=[state(LINE, stage, stage, stage, preserve=True)],
                           requires=list(requires), reply=[reply]))

    def reward(name, npc, keywords, topic, storage, reply, lines, **extra):
        callbacks.append(dict(
            key=f"oteryn:quest-reward/tibia-tales/jack-{name}", quest=QUEST,
            npc=f"oteryn:npc.{npc}", keywords=keywords, topic=topic, next_topic=0,
            storage=storage, take=[], give=None, outfit=None, reply=[reply],
            sources=[source(npc, lines)], **extra,
        ))

    def transition(name, npc, keywords, topic, before, after, reply, lines, **extra):
        reward(name, npc, keywords, topic, [state(LINE, before, before, after)],
               reply, lines, **extra)

    statue = position(33277, 31754, -7)
    base = dict(quest=QUEST, trigger="use", requires_world_admission=True,
                selector=dict(position=statue, ordinal=1, unique=None, action=None, appearance=2071),
                lever=None, reversible=False, passages=[], teleport=None, offerings=[],
                return_on_failure=False, failure_message=None)
    flag("quest_line", source("spectulus", "167-194,286-340"), 2147483647)
    flag("statue", source("jack", "154-162"), 2, -1)
    flag("mother", source("mother_of_jack", "70-94"))
    flag("sister", source("sister_of_jack", "70-100"))
    flag("last_mission_state", source("jack", "103-150"), 2)

    for index, (kit, furniture, name) in enumerate(KITS, 1):
        track = f"furniture{index:02}"
        flag(track, KIT_SOURCE)
        world.append(dict(base, key=f"oteryn:quest-callback/tibia-tales/jack-kit-{kit}",
                          storage=[state(LINE, 3, 3, 3, preserve=True),
                                   state(JACK + track, 0, 0, 1)],
                          item_on_target=dict(item=item(kit), count=1, replacement=None,
                                              target_replacement=None, selected_instance=True),
                          effects=dict(place_item=furniture,
                                       direct_use_area=[position(33273, 31754, -7),
                                                        position(33278, 31759, -7)],
                                       player_speech=f"Jack: Why did you put a {name} in my house?"),
                          success_message=f"You set up the {name}.", sources=[KIT_SOURCE]))

    world.append(dict(
        base, key="oteryn:quest-callback/tibia-tales/jack-statue",
        storage=[state(LINE, 7, 7, 8), state(JACK + "statue", 1, 1, 2)],
        item_on_target=dict(item=item(3456), count=1, replacement=None,
                            target_replacement=None, reusable=True, selected_instance=True),
        item_reward=dict(item=item(10426), count=1),
        effects=dict(transform=2066, reset_after_ms=120000, magic=dict(position=statue, effect=3)),
        sources=[PREFIX + "scripts/lib/register_actions.lua:831-845"],
    ))

    offer("spectulus", ["mission"], 0, 27, 0, "Will you help me find my missing assistant?",
          [requirement(SEA, 10)])
    offer("spectulus", ["yes"], 27, 28, 0, "Jack vanished testing my machine. Will you help?",
          [requirement(SEA, 10)])
    offer("spectulus", ["yes"], 28, 29, 0, "I think he is still on this world. Ready to find him?",
          [requirement(SEA, 10)])
    reward("accept", "spectulus", ["yes"], 29,
           [state(LINE, 0, 0, 1), state(START, 0, 1, 1, at_least=True)],
           "Ask Jack about me and see what he remembers.", "305-313",
           participants=[dict(quest="oteryn:quest.sea_of_light_quest", storage=[state(SEA, 10, 10, 11)])])
    offer("jack", ["spectulus"], 0, 1, 1, "Is that someone's name?")
    offer("jack", ["yes"], 1, 2, 1, "And you say I used to work for him in Edron?")
    transition("first-talk", "jack", ["yes"], 2, 1, 2, "I think you have the wrong man.", "123-139")
    offer("spectulus", ["mission"], 0, 30, 2, "Did you talk to Jack?")
    offer("spectulus", ["yes"], 30, 31, 2, "He remembers nothing? We will have to try another way.")
    transition("furniture-task", "spectulus", ["yes"], 31, 2, 3,
               "Set up a red chair, globe, telescope, rocking horse and large amphora where Jack lives.",
               "314-324")
    offer("jack", ["furniture"], 0, 3, 3, "Why did you bring furniture into my home? Who sent you?")
    transition("furniture-talk", "jack", ["spectulus"], 3, 3, 4,
               "I have always lived here with my family. I am staying here.", "95-110")
    offer("spectulus", ["mission"], 0, 32, 4, "Would you try talking to his family?")
    transition("family-task", "spectulus", ["yes"], 32, 4, 5,
               "Tell his mother and sister what happened.", "325-332")
    offer("mother_of_jack", ["jack"], 0, 1, 5, "What about my son?",
          [requirement(JACK + "mother", 0)])
    offer("mother_of_jack", ["yes"], 1, 2, 5, "He has not done anything wrong, has he?")
    offer("mother_of_jack", ["no"], 2, 3, 5, "Did he go to Edron often?")
    reward("mother", "mother_of_jack", ["yes"], 3,
           [state(LINE, 5, 5, 5, preserve=True), state(JACK + "mother", 0, 0, 1)],
           "He owes me an explanation about his work at the Academy.", "69-94")
    offer("sister_of_jack", ["jack"], 0, 1, 5, "Has Jack gotten into trouble?",
          [requirement(JACK + "mother", 1)])
    offer("sister_of_jack", ["yes"], 1, 2, 5, "Did Jack go to Edron without telling us?")
    offer("sister_of_jack", ["yes"], 2, 3, 5, "Who did he visit?")
    offer("sister_of_jack", ["spectulus"], 3, 4, 5, "You mean he kept a whole other life from us?")
    reward("sister", "sister_of_jack", ["yes"], 4,
           [state(LINE, 5, 5, 6), state(JACK + "sister", 0, 0, 1)],
           "I am going to tell Mother.", "70-100", requires=[requirement(JACK + "mother", 1)])
    offer("spectulus", ["mission"], 0, 33, 6, "Did you convince his family?")
    transition("hobby-task", "spectulus", ["yes"], 33, 6, 7,
               "Find out what keeps him there. Ask him about his hobbies.", "334-341")
    reward("hobby", "jack", ["hobby", "hobbies"], 0,
           [state(LINE, 7, 7, 7, preserve=True), state(JACK + "statue", -1, -1, 1)],
           "I sculpt statues. That one in the corner is my finest work.", "154-162")
    transition("statue-talk", "jack", ["hi", "hello"], 0, 8, 9,
               "You destroyed my sculpture. Fine. Tell Spectulus I will see him.", "66-76")
    transition("report", "spectulus", ["mission"], 0, 9, 10,
               "I found a letter from my actual assistant. The man you met is someone else. Thank you for your help.",
               "182-195", experience=6000)
    for answer, topic, outcome, achievement, lines, reply in [
        ("no", 5, 1, "truth_be_told", "111-126", "I appreciate that you told me the truth."),
        ("yes", 6, 2, "you_don_t_know_jack", "137-150", "I think I will go talk to Spectulus."),
    ]:
        offer("jack", [answer], 0, topic, 10, "Are you sure you are telling me the truth?")
        reward(f"final-{answer}", "jack", [answer], topic,
               [state(LINE, 10, 10, 11), state(JACK + "last_mission_state", 0, 0, outcome)],
               reply, lines, achievement=f"oteryn:achievement/{achievement}")

    by_key = lambda row: row["key"]
    upsert("world-callbacks", "callbacks", world, by_key)
    upsert("npc-callbacks", "tracks", tracks, by_key)
    upsert("npc-callbacks", "callbacks", callbacks, by_key)
    upsert("npc-offers", "offers", offers,
           lambda row: (row["npc"], tuple(row["keywords"]), row["topic"], row["next_topic"]))


def greetings():
    path = ROOT / "content/dialogues/quests/tibia-tales-greetings.json"
    rows = [dict(npc=f"oteryn:npc.{npc}", greet=reply, farewell="Farewell.", walkaway="Farewell.")
            for npc, reply in [
                ("daniel_steelsoul", "Welcome to Edron."),
                ("jack", "What brings you here?"),
                ("mother_of_jack", "Why have you come into our house?"),
                ("sister_of_jack", "Hello. Can I help you?"),
            ]]
    write_rows(path, "npcs", rows, lambda row: row["npc"])


if __name__ == "__main__":
    spider_cult()
    jack_journey()
    greetings()
