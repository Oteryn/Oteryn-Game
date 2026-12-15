"""Lower the Measuring Tibia recipe to the Charos NPC programme."""
import json
import sys
from pathlib import Path

QUEST = "oteryn:quest.authored.measuring_tibia_quest"
TRACK = "oteryn:quest-progress/authored/measuring_tibia_quest/report"
OUTPUT = "content/dialogues/quest-rules/quest-authored-measuring-tibia.json"
JOURNAL = "content/quests/missions/measuring-tibia-journal.json"
CRYSTAL = {
    "revision": "201189f871d23597b82caf88fd611454a2ddefb8",
    "path": "data-global/npc/charos.lua",
    "sha256": "4c784b3044bca55810078be4bcb779afd82450e74e42dba564f1129565316d6e",
}
# Dialogue text: TibiaWiki Measuring Tibia Quest/Spoiler (revid 1198901) and the
# s2ward/tibia transcript data/npcs/text/Thais/Adventurers'_Guild/Charos.txt at
# 8824eb38872a1174b0f0c923e08719e981f32ecc. Schema-2 sources admit only fandom URLs.


def generate(root):
    def read(path):
        return json.loads((root / path).read_bytes())

    definition = next(
        entry["definition"]
        for entry in read("content/quests/definitions/quests-00300-00351.json")["records"]
        if entry["definition"]["identity"]["key"] == QUEST
    )
    recipe = definition["recipe"]
    regions = read("content/cyclopedia/source-region-admission.json")["regions"]
    areas = {}
    for path in sorted((root / "content/world/areas/regions").glob("areas-*.json")):
        for area in read(path)["areas"]:
            if area["parent"] is None:
                areas[area["name"]] = area["provenance"]["source_id"]
    area_ids = sorted(areas[name] for name in regions)
    thresholds = []
    for stage in recipe["stages"]:
        if stage["kind"] == "explore":
            thresholds.append(stage["count"] + (thresholds[-1] if thresholds else 0))
    if len(thresholds) != 3 or thresholds[-1] != len(area_ids):
        raise ValueError("Measuring Tibia milestones must cover the listed atlas regions")

    outfit = next(
        entry for entry in read("content/cosmetics/outfits/authoring.json")["document"]["outfits"]
        if entry["key"] == "oteryn:outfit.discoverer"
    )
    sources = ["oteryn-authored:chosen-recipe:measuring-tibia-quest:authored-r1"]
    sources.extend(ref["url"] for ref in recipe["source_refs"] if ref["provider"] == "tibia_fandom")
    achievements = [r["name"] for r in recipe["reward_intents"] if r["kind"] == "achievement"]
    if achievements != ["Widely Travelled", "Measuring the World"]:
        raise ValueError("Measuring Tibia achievements changed")
    rules = []

    def rule(name, words, line, effects=(), guards=(), topics=None, completes=False):
        rules.append(dict(
            key=f"oteryn:quest-npc/measuring-tibia/charos/{name}", quest=QUEST,
            npc="oteryn:npc.charos", trigger="say", keywords=list(words),
            topics=topics, guards=list(guards),
            reply=line if isinstance(line, list) else [line], effects=list(effects),
            completes=completes, sources=sources,
        ))

    def at(op, stage):
        return dict(kind="storage", track=TRACK, op=op, value=stage)

    def advance(stage):
        return dict(kind="set", track=TRACK, value=stage)

    def topic(value):
        return dict(kind="set_topic", value=value)

    # Global transcript (Charos.txt and the TibiaWiki spoiler): discovering or
    # map explains the project; outfit/addon -> yes -> yes asks for the count.
    rule("project", ["discovering", "map"], [
        "We are currently working on a huge and very ambitious project: We try to chart the world of Tibia! I know what you might think: Are there so many undiscovered places on this world? And the answer is: Yes! ...",
        "There are many secret, hidden or hardly accessible places and sites. We want to create a detailed and accurate map of our world - and we are searching for assistance concerning this project. ...",
        "So, if you want to discover Tibia's secrets, go out and discover our world, step by step and area by area. If you contribute to this project to a certain extent, you can gain the right to wear our Discoverer outfit.",
    ])
    rule("area", ["area"], "As an area we regard larger regions surrounding - for example - the big cities of Tibia. The Kazordoon mountains would be such an area as well as the Venorean swamps or the island of Oramond.")
    rule("offer", ["outfit", "addon"], "Are you interested in wearing our Discoverer outfit?", [topic(1)])
    rule("decline", ["no"], "Farewell then.", [topic(0)], topics=[1, 2])
    explain = "I provide the outfit as well as two addons. For the outfit you need to fully discover ten areas of Tibia, for the first addon you have to discover fifteen. For the second addon you need to discover twenty areas. ..."
    rule("explain", ["yes"], [explain, "Are you interested in dressing like a real discoverer?"], [topic(2)], topics=[1])
    ask = "How many areas do you have fully discovered yet: ten, fifteen or twenty?"
    rule("enrol", ["yes"], ask, [advance(1), topic(3)], [at("eq", 0)], topics=[2])
    rule("ask", ["yes"], ask, [topic(3)], [at("ge", 1)], topics=[2])
    words = ["ten", "fifteen", "twenty"]
    gained = ["this outfit", "the first addon to this outfit", "the second addon to this outfit"]
    granted = ["the Discoverer outfit", "the first addon to the Discoverer outfit", "the second addon to the Discoverer outfit"]
    for stage, (threshold, word) in enumerate(zip(thresholds, words, strict=True), 1):
        final = stage == len(thresholds)
        addon = (0, 1, 2)[stage - 1]
        effects = [advance(stage + 1), topic(0)] + [
            dict(kind="outfit_addon" if addon else "outfit", look_type=outfit[sex]["id"], addon=addon)
            for sex in ("female", "male")
        ]
        # Widely Travelled comes with the outfit, Measuring the World with the
        # second addon (TibiaWiki Measuring Tibia Quest/Spoiler).
        if stage == 1:
            effects.append(dict(kind="achievement", name=achievements[0]))
        if final:
            effects.append(dict(kind="achievement", name=achievements[1]))
        rule(f"{word}-gained", [word], f"I'm sorry. But you already gained {gained[stage - 1]}.",
             [topic(0)], [at("ge", stage + 1)], topics=[3])
        rule(f"report-{threshold}", [word], f"Very good! You gained {granted[stage - 1]}.", effects,
             [at("eq", stage), dict(kind="cyclopedia_areas", areas=area_ids, minimum=threshold)],
             topics=[3], completes=final)
        rule(f"pending-{threshold}", [word],
             f"I'm sorry, that's not enough. Return if you have fully discovered {word} areas.",
             [topic(0)], [at("le", stage)], topics=[3])
    payload = dict(
        schema=2, quest=QUEST, premium_required=recipe["requirements"]["premium"],
        tracks=[dict(key=TRACK, quest=QUEST, initial=0, min=0, max=4, sources=sources)],
        rules=rules, source_files=[CRYSTAL],
    )
    journal = dict(
        quest=QUEST, title=definition["display_name"], track=TRACK,
        stages=[
            f"Complete {threshold} regions in the Cyclopedia and report to Charos."
            for threshold in thresholds
        ] + ["You submitted your final survey and earned the Discoverer outfit and both addons."],
    )
    return {path: json.dumps(document, indent=2) + "\n"
            for path, document in [(OUTPUT, payload), (JOURNAL, journal)]}


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[3]
    for path, text in generate(root).items():
        if "--check" in sys.argv:
            if (root / path).read_text(encoding="utf-8") != text:
                raise SystemExit(f"outdated {path}")
            continue
        (root / path).write_text(text, encoding="utf-8")
