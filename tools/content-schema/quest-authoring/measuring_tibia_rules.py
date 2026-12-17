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
    words = ["discovering", "map", "atlas", "survey", "report", "discoverer", "outfit"]
    achievements = [r["name"] for r in recipe["reward_intents"] if r["kind"] == "achievement"]
    if achievements != ["Widely Travelled", "Measuring the World"]:
        raise ValueError("Measuring Tibia achievements changed")
    rules = []

    def rule(name, stage, line, effects=(), guards=(), completes=False, *,
             keywords=words, topics=None):
        rules.append(dict(
            key=f"oteryn:quest-npc/measuring-tibia/charos/{name}", quest=QUEST,
            npc="oteryn:npc.charos", trigger="say", keywords=keywords,
            **({"topics": topics} if topics is not None else {}),
            guards=[*([at("eq", stage)] if stage is not None else []), *guards],
            reply=line if isinstance(line, list) else [line], effects=list(effects), completes=completes, sources=sources,
        ))

    def at(op, stage):
        return dict(kind="storage", track=TRACK, op=op, value=stage)

    def advance(stage):
        return dict(kind="set", track=TRACK, value=stage)

    def topic(value):
        return dict(kind="set_topic", value=value)

    # Charos's global dialogue offers the outfit, explains the milestones,
    # and then asks the player to name a completed survey milestone.
    rule("project", None, "We are charting Tibia, including places travelers rarely reach. Finish surveys to help us build a better map.",
         keywords=["discovering", "map"])
    rule("area", None, "Each survey covers a region, such as the Kazordoon mountains, the Venorean swamps, or Oramond.",
         keywords=["area"])
    rule("offer", None, "Would you like to earn the Discoverer outfit?", [topic(1)],
         keywords=["outfit", "addon"])
    rule("decline", None, "Farewell then.", [topic(0)], keywords=["no"], topics=[1, 2])
    rule("explain", None, [
        "Complete ten areas for the outfit, fifteen for the first addon, and twenty for the second.",
        "Would you like to take part?",
    ], [topic(2)], keywords=["yes"], topics=[1])
    ask = "How many areas have you fully surveyed: ten, fifteen, or twenty?"
    rule("enrol-dialogue", 0, ask, [advance(1), topic(3)], keywords=["yes"], topics=[2])
    rule("ask", None, ask, [topic(3)], [at("ge", 1)], keywords=["yes"], topics=[2])

    rule("enrol", 0, "Open your Cyclopedia to see your atlas. Find the points of interest in each surveyable subarea, then report back when you have charted ten regions.", [advance(1)])
    replies = [
        "Your first survey is accepted. The Discoverer outfit is yours. Report again at fifteen regions.",
        "I have recorded your second survey and unlocked the first addon. Chart twenty regions for the final report.",
        "Your atlas is complete. I have recorded your final survey and unlocked the second addon.",
    ]
    count_words = ["ten", "fifteen", "twenty"]
    rewards = ["the Discoverer outfit", "the first addon", "the second addon"]
    for stage, (threshold, reply, word, reward) in enumerate(
        zip(thresholds, replies, count_words, rewards, strict=True), 1
    ):
        final = stage == len(thresholds)
        addon = (0, 1, 2)[stage - 1]
        effects = [advance(stage + 1)] + [
            dict(kind="outfit_addon" if addon else "outfit", look_type=outfit[sex]["id"], addon=addon)
            for sex in ("female", "male")
        ]
        if stage == 1:
            effects.append(dict(kind="achievement", name=achievements[0]))
        if final:
            effects.append(dict(kind="achievement", name=achievements[1]))
        surveyed = dict(kind="cyclopedia_areas", areas=area_ids, minimum=threshold)
        rule(f"{word}-gained", None, f"You already gained {reward}.",
             [topic(0)], [at("ge", stage + 1)], keywords=[word], topics=[3])
        rule(f"{word}-report", stage, f"Your survey is accepted. You earned {reward}.",
             [*effects, topic(0)], [surveyed], final, keywords=[word], topics=[3])
        rule(f"{word}-pending", None,
             f"That's not enough. Return when you have fully surveyed {word} areas.",
             [topic(0)], [at("le", stage)], keywords=[word], topics=[3])
        # The existing report route also settles Widely Travelled for players
        # who passed the first milestone before it granted the achievement.
        report_effects = [*effects, dict(kind="achievement", name=achievements[0])] if final else effects
        rule(f"report-{threshold}", stage, reply, report_effects, [surveyed], final)
        rule(f"pending-{threshold}", stage,
             f"Keep surveying. I can accept your next report once you have completed {threshold} regions.")
    rule("complete", 4, "Your completed atlas is already in the guild records.")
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
