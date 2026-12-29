"""Emit pinned batch-three A NPC rules without evaluating donor Lua.

The reviewed source documents live beside this generator. Rule order is a
semantic part of Lua if/elseif lowering and is deliberately never sorted.
"""

import argparse
import copy
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[3]
PIN = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:"
QUESTS = {
    "djinn_war_efreet": "oteryn:quest.the_djinn_war_efreet_faction",
    "djinn_war_marid": "oteryn:quest.the_djinn_war_marid_faction",
    "white_raven_monastery": "oteryn:quest.the_white_raven_monastery_quest",
    "bigfoot_burden": "oteryn:quest.bigfoot_s_burden_quest",
    "fathers_burden": "oteryn:quest.a_father_s_burden_quest",
    "hot_cuisine": "oteryn:quest.hot_cuisine_quest",
    "in_service_of_yalahar": "oteryn:quest.in_service_of_yalahar_quest",
    "the_paradox_tower": "oteryn:quest.the_paradox_tower_quest",
    "the_hidden_city_of_beregar": "oteryn:quest.the_hidden_city_of_beregar_quest",
    "the_cursed_crystal": "oteryn:quest.tibia_tales",
    "the_way_of_the_monk": "oteryn:quest.the_way_of_the_monk_quest",
}


def validate_document(document):
    quest = document.get("quest")
    if document.get("schema") != 1 or quest not in QUESTS.values():
        raise ValueError("Wrong quest document")
    keys = set()
    for track in document["tracks"]:
        if track["quest"] != quest or not track["min"] <= track["initial"] <= track["max"]:
            raise ValueError(f"Wrong track owner or bounds: {track['key']}")
    for rule in document["rules"]:
        if rule["key"] in keys:
            raise ValueError(f"Duplicate rule: {rule['key']}")
        keys.add(rule["key"])
        if rule["quest"] != quest or not rule["npc"].startswith("oteryn:npc."):
            raise ValueError(f"Wrong rule owner: {rule['key']}")
        if rule["trigger"] not in {"say", "greet"}:
            raise ValueError(f"Wrong trigger: {rule['key']}")
        if not rule["sources"] or any(not source.startswith(PIN) for source in rule["sources"]):
            raise ValueError(f"Unpinned source: {rule['key']}")
        if rule["trigger"] == "say" and not rule["keywords"] and not rule.get("any_message", False):
            raise ValueError(f"Missing utterance selector: {rule['key']}")
        if rule.get("keyword_mode", "msg_contains") not in {"msg_contains", "substring", "exact"}:
            raise ValueError(f"Unknown utterance match: {rule['key']}")
        if any(not isinstance(reply, str) or not reply for reply in rule["reply"]):
            raise ValueError(f"Empty reply: {rule['key']}")


def grindstone_reports(document):
    """https://tibia.fandom.com/wiki/Bigfoot%27s_Burden_Quest/Spoiler#Grindstone_Hunt"""
    # The successful stone callback records pickup time. Existing saves without
    # a pickup timestamp retain their normal reward.
    tracks = document["tracks"]
    status = next(t for t in tracks if t["key"].endswith("/grindstone_status"))
    clock = status["key"].replace("grindstone_status", "grindstone_found_at")
    stone = PIN + "data-global/scripts/quests/bigfoot_burden/actions_stone.lua:1-22"
    tracks.insert(tracks.index(status), dict(status, key=clock, sources=[stone]))

    rules = document["rules"]
    reports = [r for r in rules if "/gnomeral/branch-214-27-1-1" in r["key"]]
    late = []
    for report in reports:
        # The mission requires rank 480, so only the last two promotion
        # brackets and the ordinary report can match.
        if report["key"].endswith(("-rank-26", "-rank-27")):
            continue
        row = copy.deepcopy(report)
        row["key"] = row["key"].replace("214-27-1-1", "214-27-1-1-late")
        row["sources"].append(stone)
        row["guards"].extend([
            {"kind": "storage", "track": clock, "op": "ge", "value": 0},
            {"kind": "storage_time", "track": clock, "op": "lt", "offset_seconds": -3600},
        ])
        row["reply"] = [row["reply"][0].split(" Take your tokens")[0]]
        row["effects"] = [e for e in row["effects"] if e.get("item") != "oteryn:item.tibia.i15698"]
        [rank] = [e for e in row["effects"] if e["kind"] == "add" and e["track"].endswith("/rank")]
        # Promotion guards compare the old score against the post-award bracket.
        for guard in row["guards"]:
            if guard["op"] == "between" and guard["track"] == rank["track"]:
                guard["value"] += rank["value"] - 5
                guard["maximum"] += rank["value"] - 5
        rank["value"] = 5
        late.append(row)
    first = rules.index(reports[0])
    rules[first:first] = late


def materialize(quest, check=False):
    source = HERE / "npc" / f"{quest}.json"
    target = REPO / "content/dialogues/quest-rules" / f"quest-batch3-a-{quest}.json"
    document = json.loads(source.read_text())
    if document["quest"] != QUESTS[quest]:
        raise ValueError(f"Wrong quest source: {source}")
    if quest == "bigfoot_burden":
        grindstone_reports(document)
    if quest == "fathers_burden":
        # https://tibia.fandom.com/wiki/A_Father%27s_Burden_Quest/Spoiler#Mission
        # Tereban initializes every pending material to 1 on acceptance (Crystal
        # tereban_functions.lua:173-181). An absent flag cannot authorize a debit.
        for rule in document["rules"]:
            if rule.get("keyword_mode") == "exact" and rule["key"].endswith("-offer"):
                [pending] = rule["guards"]
                pending.update(op="eq", value=1)
                rule["sources"].append(PIN + "data-global/npc/tereban_functions.lua:173-181")
    validate_document(document)
    if quest == "the_hidden_city_of_beregar":
        # Native STEP measures the 180-second payment window from its start.
        [payment] = [rule for rule in document["rules"]
                     if rule["key"].endswith("/pythius_the_rotten/golden-mug")]
        [clock] = [effect for effect in payment["effects"]
                   if effect["kind"] == "set_now_plus" and effect["value"] in (0, 180)]
        clock["value"] = 0
    payload = json.dumps(document, ensure_ascii=False, indent=2) + "\n"
    if check:
        if not target.exists() or target.read_text() != payload:
            raise ValueError(f"Stale generated dialogue: {target}")
    else:
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(payload)
        legacy = REPO / "content/dialogues/definitions" / target.name
        if legacy.exists():
            # Only migrate an identical output from this generator, never an
            # ordinary authored dialogue shard that happens to share a name.
            legacy_document = json.loads(legacy.read_text())
            if legacy_document.get("schema") != 1 or legacy_document.get("quest") != QUESTS[quest] or "rules" not in legacy_document:
                raise ValueError(f"Refusing to migrate unrelated file: {legacy}")
            legacy.unlink()
    return len(document["rules"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--quest", choices=sorted(QUESTS))
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    quests = [args.quest] if args.quest else [q for q in sorted(QUESTS) if (HERE / "npc" / f"{q}.json").exists()]
    for quest in quests:
        print(f"{quest}: {materialize(quest, args.check)} rules")


if __name__ == "__main__":
    main()
