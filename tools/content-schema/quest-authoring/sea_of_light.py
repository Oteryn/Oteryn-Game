"""Lower Sea of Light into the existing NPC programme and native Use registries."""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.sea_of_light_quest"
TRACK = "oteryn:quest-progress/quest/u8_54/sea_of_light/"
CRYSTAL = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/"
NPC_PATH = "content/dialogues/quest-rules-supplemental/sea-of-light.json"
USE_PATH = "content/quests/world-callbacks/sea-of-light.json"
CORPSE_PATH = "content/quests/npc-callbacks/sea-of-light.json"
CUSTODY_PATH = "tools/content-schema/native-gameplay/authored-npc-item-custody.json"


def item(number):
    return f"oteryn:item.tibia.i{number}"


def storage(name, value, op="eq"):
    return dict(kind="storage", track=TRACK + name, op=op, value=value)


def write(**values):
    return [dict(kind="set", track=TRACK + name, value=value) for name, value in values.items()]


def xp(amount):
    return dict(kind="experience", amount=amount)


def carried(kind, number, count=1, **fields):
    return dict(kind=kind, item=item(number), count=count, **fields)


def dialogue():
    rules = []

    def add(npc, name, word, stage, reply, *, topic=None, next_topic=None,
            guards=(), effects=(), lines, completes=False):
        rule = dict(
            key=f"oteryn:quest-npc/sea-of-light/{npc}/{name}", quest=QUEST,
            npc="oteryn:npc." + npc, trigger="say", keywords=[word], keyword_mode="exact",
            guards=[storage("questline", stage, "eq") if stage is not None else storage("questline", 1, "lt"), *guards],
            reply=[reply], effects=list(effects), sources=[CRYSTAL + f"npc/{npc}.lua:{lines}"],
        )
        if topic is not None:
            rule["topics"] = [topic]
        if next_topic is not None:
            rule["effects"].append(dict(kind="set_topic", value=next_topic))
        if completes:
            rule["completes"] = True
        rules.append(rule)

    s, b = "spectulus", "shoddy_beggar"
    add(s, "offer", "mission", None, "I'm looking for the inventor of a device that could sail among the stars. Will you investigate?", next_topic=1, lines="113-116")
    add(s, "accept", "yes", None, "Ask the beggar in Edron about the inventor and bring back any plans you find.", topic=1, next_topic=0, effects=[xp(100), *write(questline=1, mission1=1)], lines="203-212")
    add(s, "beggar-hint", "mission", 1, "The beggar in Edron knows about the device. Ask him about his work.", lines="117-118")
    add(b, "device", "device", 1, "I built the device. Ask me about my work as a {scientist}.", lines="73-76")
    # Keep both source one-gold charges in the plans grant's single carried-item receipt.
    add(b, "scientist", "scientist", 1, "I still have the plans. For two gold coins, I'll let you take them to Spectulus. Agreed?", next_topic=11, lines="77-131")
    add(b, "give-plans", "yes", 1, "Take this copy and bring it to Spectulus in Edron.", topic=11, next_topic=0,
        guards=[carried("item", 3031, 2)], effects=[carried("take_item", 3031, 2), carried("give_item", 9696), *write(questline=2, mission1=2)], lines="129-135")
    add(b, "missing-payment", "yes", 1, "Bring two gold coins and ask me again.", topic=11, lines="77-103")
    add(s, "hand-in", "mission", 2, "I'll study the plans. Give me half an hour to work out what went wrong.",
        guards=[carried("item", 9696)], effects=[carried("take_item", 9696), xp(400), *write(questline=3, mission1=3),
        dict(kind="set_now_plus", track=TRACK + "study_timer", value=1800)], next_topic=0, lines="119-130")
    add(s, "missing-plans", "mission", 2, "Bring me the beggar's plans so I can start the reconstruction.", lines="119-123")
    expired = [storage("study_timer", 0, "gt"), dict(kind="storage_time", track=TRACK + "study_timer", op="lt")]
    add(s, "study-ready", "mission", 3, "I found the flaw. The device needs a special crystal. Shall I explain?", guards=expired, next_topic=2, lines="131-138")
    add(s, "study-pending", "mission", 3, "I'm still working through the plans. Check back when the study is finished.", lines="131-136")
    add(s, "explain-crystal", "yes", 3, "The original device needed a mirror crystal. Would you help me find another?", topic=2, next_topic=3, guards=expired, lines="213-215")
    add(s, "explain-collector", "yes", 3, "A collector has one. To reach its lair, you need a rare crystal to offer at its well. Will you go?", topic=3, next_topic=4, guards=expired, lines="216-218")
    add(s, "open-mines", "yes", 3, "Take a pick to the Lost Mines west of Edron and look for the crystal deposit.", topic=4, next_topic=0, guards=expired,
        effects=write(questline=4, mission1=4, mission2=1), lines="219-227")
    add(s, "mine-hint", "mission", 4, "Look for the crystal deposit in the Lost Mines west of Edron. You'll need a pick.", lines="139-140")
    add(s, "inspect-crystal", "mission", 5, "That's the right crystal. Keep it for the offering, and ask me for your next mission.", guards=[carried("item", 9697)],
        effects=[xp(500), *write(questline=6, mission2=3)], next_topic=0, lines="141-153")
    add(s, "missing-crystal", "mission", 5, "I'll need to see the rare crystal before you go to the well.", lines="141-145")
    add(s, "offer-well", "mission", 6, "Can you offer the rare crystal at the well near Carlin?", next_topic=5, lines="154-156")
    add(s, "explain-well", "yes", 6, "Use the crystal at the pedestal to enter the lair. Are you ready?", topic=5, next_topic=6, lines="228-230")
    add(s, "give-device", "yes", 6, "Use this carrying device to pack the mirror crystal before bringing it back.", topic=6, next_topic=0,
        effects=[carried("give_item", 9698), *write(questline=7, mission3=1)], lines="231-236")
    add(s, "well-hint", "mission", 7, "Try the pedestal on the ice isle near Carlin. Keep the carrying device with you.", lines="157-158")
    add(s, "collector-hint", "mission", 8, "Find the Collector and recover the mirror crystal with your carrying device.", lines="159-160")
    add(s, "offer-return", "mission", 9, "May I take the filled device and extract the mirror crystal?", guards=[carried("item", 9699)], next_topic=7, lines="161-168")
    add(s, "missing-device", "mission", 9, "Bring me the mirror crystal inside the device I gave you.", lines="161-166")
    add(s, "return-crystal", "yes", 9, "The crystal slipped and broke during extraction. Take these gems for bringing it all this way.", topic=7, next_topic=0,
        guards=[carried("item", 9699)], effects=[carried("take_item", 9699), carried("give_item", 3028, 10),
        carried("give_item", 3037), xp(1000), *write(questline=10, mission3=4)], lines="237-253", completes=True)
    tracks = [
        dict(key=TRACK + name, quest=QUEST, initial=-1, min=-1, max=maximum,
             sources=[CRYSTAL + "lib/core/storages.lua:1613-1618"])
        for name, maximum in (("mission1", 4), ("mission2", 3), ("mission3", 4),
                              ("questline", 11), ("study_timer", 2**63 - 1))
    ]
    return dict(schema=1, quest=QUEST, tracks=tracks, rules=rules)


def position(x, y, z):
    return dict(x=x, y=y, floor=-z)


def callbacks():
    def use(name, at, ordinal, appearance, tool, stage, mission, *, source,
            reusable=False, teleport=None, reward=None):
        result = dict(
            key=f"oteryn:quest-callback/sea-of-light/{name}", quest=QUEST, trigger="use",
            selector=dict(native=dict(position=at, ordinal=ordinal, appearance=appearance)),
            lever=None, reversible=False, passages=[], teleport=teleport, storage=[
                dict(track=TRACK + "questline", minimum=stage, maximum=stage, set=stage + 1),
            ], offerings=[], item_on_target=dict(item=item(tool), count=1, replacement=None,
                target_replacement=None, reusable=reusable, selected_instance=True),
            requires_world_admission=True, return_on_failure=False, failure_message=None,
            sources=[CRYSTAL + source],
        )
        if mission:
            number, before, after = mission
            result["storage"].append(dict(track=TRACK + f"mission{number}", minimum=before, maximum=before, set=after))
        if reward:
            result["item_reward"] = dict(item=item(reward), count=1, contents=[])
            result["effects"] = dict(success_percent=30)
            result["failure_message"] = "You loosen some rock, but find no crystal."
        if teleport:
            result["effects"] = dict(teleport_effect=11)
        return result

    return dict(schema=1, callbacks=[
        use("mine", position(33031, 31758, 8), 1, 7806, 3456, 4, (2, 1, 2), reusable=True,
            reward=9697, source="scripts/lib/register_actions.lua:653-669"),
        # The source checks position only. Use the retained, immovable top object
        # at that coordinate as the exact client-selectable target.
        use("well", position(32011, 31709, 7), 4, 7741, 9697, 7, (3, 1, 2),
            teleport=position(32017, 31730, 8), source="scripts/quests/sea_of_light/actions_sea_of_light.lua:1-21"),
    ])


def corpse_callback():
    return dict(schema=1, tracks=[], callbacks=[dict(
        key="oteryn:quest-reward/sea-of-light/pack-mirror-crystal",
        quest=QUEST, npc="oteryn:npc.spectulus", keywords=["collect"], topic=0, next_topic=0,
        carried_item=item(9698), creature_target="oteryn:creature.the_collector",
        corpse_target=dict(appearance=9695, maximum_age_ms=60_000),
        storage=[
            dict(track=TRACK + "questline", minimum=8, maximum=8, set=9),
            dict(track=TRACK + "mission3", minimum=2, maximum=2, set=3),
        ],
        take=[dict(item=item(9698), count=1)], give=dict(item=item(9699), count=1, contents=[]),
        outfit=None, achievement=None, reply=["You secure the mirror crystal inside the carrying device."],
        sources=[CRYSTAL + "scripts/quests/sea_of_light/actions_sea_of_light.lua:24-42"],
    )])


def encode(document):
    return (json.dumps(document, indent=2) + "\n").encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    npc = encode(dialogue())
    custody = json.loads((ROOT / CUSTODY_PATH).read_bytes())
    entry = dict(path=NPC_PATH, sha256=hashlib.sha256(npc).hexdigest(), quest=QUEST)
    custody["inputs"] = [row for row in custody["inputs"] if row["path"] != NPC_PATH] + [entry]
    for path, raw in [(NPC_PATH, npc), (USE_PATH, encode(callbacks())),
                      (CORPSE_PATH, encode(corpse_callback())), (CUSTODY_PATH, encode(custody))]:
        output = ROOT / path
        if args.check:
            if output.read_bytes() != raw:
                raise SystemExit("Sea of Light authoring drift: " + path)
        else:
            output.write_bytes(raw)


if __name__ == "__main__":
    main()
