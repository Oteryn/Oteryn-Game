"""Generate the verified Make Believe contacts from the canonical chosen recipe."""

import hashlib
import json
from pathlib import Path

from questpc_native_anchors import NativeAnchors

ROOT = Path(__file__).resolve().parents[3]
QUEST = "oteryn:quest.authored.make_believe_quest"
TRACK = "oteryn:quest-progress/make-believe/story"
WAYLAND = "oteryn:npc.wayland_smythers"
CRYSTAL = (
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
    "data-global/npc/wayland_smythers.lua"
)
POCARO = "oteryn:npc.mayor_pocaro"
POCARO_SOURCE = (
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
    "data-global/npc/mayor_pocaro.lua:54-69"
)
THALASSARA = (
    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
    "data-global/world/15.30/Thalassara_34010_32470_7_1530.otbm"
)
SPOILER = "https://tibia.fandom.com/index.php?curid=110968&oldid=1202338"


def build():
    definitions = json.loads(
        (ROOT / "content/quests/definitions/quests-00300-00351.json").read_text()
    )["records"]
    recipe = next(
        row["definition"]["recipe"]
        for row in definitions
        if row["definition"]["identity"]["key"] == QUEST
    )
    requirements = recipe["requirements"]
    minimum_level, premium = requirements["min_level"], requirements["premium"]
    sources = [CRYSTAL, SPOILER]

    def contact(name, keyword, topic, next_topic, current, after, reply):
        storage = dict(track=TRACK, minimum=current, maximum=current, set=after)
        if current == after:
            storage["preserve"] = True
        return dict(
            key=f"oteryn:quest-reward/make-believe/{name}",
            quest=QUEST,
            npc=WAYLAND,
            keywords=[keyword],
            topic=topic,
            next_topic=next_topic,
            storage=[storage],
            requires_premium=premium,
            take=[],
            give=None,
            outfit=None,
            achievement=None,
            reply=[reply],
            sources=sources,
        )

    accept = contact("accept", "yes", 110, 0, 0, 1,
                     "The supply ships leave from a concealed storehouse in Venore. Ask me about {infiltration}.")
    accept["minimum_level"] = minimum_level
    accept["failure_reply"] = [f"You need level {minimum_level} and Premium to take this assignment."]
    decline = "Speak to me again when you are ready."
    alternatives = [
        contact("offer", "further", 0, 110, 0, 0,
                "Will you look for Doctor Marrow on Thalassara? Say {yes} to accept or {no} to decline."),
        contact("decline", "no", 110, 0, 0, 0, decline),
        contact("storehouse-briefing", "infiltration", 0, 111, 1, 1,
                "Use a cargo crate as cover. Keep moving, avoid the guards and noisy grates, and reach the northwest loading area. Have you understood? {yes} or {no}?"),
        contact("decline-storehouse", "no", 111, 0, 1, 1, decline),
        contact("storehouse-ready", "yes", 111, 0, 1, 2,
                "Once you reach Thalassara, speak to Mayor Pocaro in Salgadora."),
    ]
    # The retained Thalassara map anchor can record arrival independently of
    # the Venore disguise route. It grants no teleport or boss credit.
    arrival = dict(x=34010, y=32470, floor=-7)
    appearance = 4597
    NativeAnchors(ROOT).validate(arrival, appearance)
    step = dict(
        key="oteryn:quest-callback/make-believe/thalassara-arrival",
        quest=QUEST,
        trigger="step_in",
        selector=dict(position=arrival, unique=None, action=None, appearance=appearance,
                      native=dict(position=arrival, appearance=appearance, ordinal=0)),
        lever=None,
        reversible=False,
        passages=[],
        teleport=None,
        storage=[dict(track=TRACK, minimum=2, maximum=2, set=3)],
        offerings=[],
        return_on_failure=False,
        failure_message=None,
        requires_world_admission=True,
        sources=[THALASSARA, SPOILER],
    )
    canonical = json.dumps(recipe, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    pocaro = contact("mayor-defence", "help", 0, 0, 3, 4,
                     "When the moonspawn attack, hold your ground and return to me once it is done.")
    pocaro["npc"] = POCARO
    pocaro["sources"] = [POCARO_SOURCE, SPOILER]
    return dict(schema=1, quests=[dict(
        quest=QUEST,
        recipe_sha256=hashlib.sha256(canonical.encode()).hexdigest(),
        sources=sources,
        admission=dict(minimum_level=minimum_level, premium=premium),
        tracks=[dict(key=TRACK, initial=0, minimum=0, maximum=4)],
        stages=[dict(key="s1", completes=False, trigger=dict(
            kind="npc_dialogue", callback=accept, alternatives=alternatives,
        )), dict(key="s2", completes=False, trigger=dict(
            kind="step_in", callback=step,
        )), dict(key="s3", completes=False, trigger=dict(
            kind="npc_dialogue", callback=pocaro,
        ))],
    )])


if __name__ == "__main__":
    output = ROOT / "content/quests/authored-bindings/make_believe_journey.json"
    output.write_text(json.dumps(build(), indent=2) + "\n")
